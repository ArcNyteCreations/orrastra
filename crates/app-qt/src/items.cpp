// SPDX-License-Identifier: GPL-3.0-or-later
#include "orrastra-qt/src/items.h"
#include "orrastra-qt/src/glue.cxx.h"

#include <QtCore/QElapsedTimer>
#include <QtGui/QFontMetricsF>
#include <QtGui/QTextLayout>
#include <QtGui/QVulkanDeviceFunctions>
#include <QtGui/QVulkanInstance>
#include <QtQuick/QQuickWindow>
#include <QtQuick/QSGMaterial>
#include <QtQuick/QSGOpacityNode>
#include <QtQuick/QSGSimpleTextureNode>
#include <QtQuick/QSGTextNode>
#include <QtQuick/QSGTransformNode>
#include <rhi/qrhi.h>

#include <memory>
#include <unordered_map>
#include <unordered_set>

namespace {

// ---- the 3D view ----

class PictureNode : public QObject, public QSGSimpleTextureNode {
public:
    explicit PictureNode(QQuickWindow *w) : window(w) {
        setFlag(UsePreprocess);
        QImage gray(1, 1, QImage::Format_RGB32);
        gray.fill(0xff3b3b3b);
        setTexture(window->createTextureFromImage(gray));
        setOwnsTexture(true);
        connect(window, &QQuickWindow::afterRendering, this, [this] { giveBack(); }, Qt::DirectConnection);
    }

    // On Qt's drawing thread, before it draws; the window's thread goes on meanwhile.
    void preprocess() override {
        Picture now = draw_view(size.width(), size.height());
        if (now.image && now.image != image) {
            image = now.image;
            setTexture(QNativeInterface::QSGVulkanTexture::fromNative(reinterpret_cast<VkImage>(image), VK_IMAGE_LAYOUT_GENERAL,
                                                                      window, QSize(now.width, now.height)));
        }
        markDirty(DirtyMaterial);
    }

    QSize size;

private:
    // Our images are always in the layout GENERAL, and Qt turns what it reads into another one: turn it back.
    void giveBack() {
        QRhiTexture *seen = image ? texture()->rhiTexture() : nullptr;
        if (!seen || seen->nativeTexture().layout == VK_IMAGE_LAYOUT_GENERAL)
            return;
        auto *all = window->rendererInterface();
        auto device = *static_cast<VkDevice *>(all->getResource(window, QSGRendererInterface::DeviceResource));
        window->beginExternalCommands();
        auto commands = *static_cast<VkCommandBuffer *>(all->getResource(window, QSGRendererInterface::CommandListResource));
        VkImageMemoryBarrier turn = {};
        turn.sType = VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER;
        turn.srcAccessMask = VK_ACCESS_SHADER_READ_BIT;
        turn.dstAccessMask = VK_ACCESS_MEMORY_READ_BIT | VK_ACCESS_MEMORY_WRITE_BIT;
        turn.oldLayout = VkImageLayout(seen->nativeTexture().layout);
        turn.newLayout = VK_IMAGE_LAYOUT_GENERAL;
        turn.srcQueueFamilyIndex = turn.dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED;
        turn.image = reinterpret_cast<VkImage>(image);
        turn.subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1};
        window->vulkanInstance()->deviceFunctions(device)->vkCmdPipelineBarrier(
            commands, VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, 0, 0, nullptr, 0, nullptr, 1,
            &turn);
        window->endExternalCommands();
        seen->setNativeLayout(VK_IMAGE_LAYOUT_GENERAL);
    }

    QQuickWindow *window;
    uint64_t image = 0;
};

// ---- the node editor ----

struct Corner { // `Vertex` in graph.rs
    float at[2], local[2], side[2], shape[2];
    uint8_t color[4], edge[4];
};

const QSGGeometry::AttributeSet &corners() {
    using A = QSGGeometry::Attribute;
    static const A all[] = {
        A::create(0, 2, QSGGeometry::FloatType, true),   A::create(1, 2, QSGGeometry::FloatType),
        A::create(2, 2, QSGGeometry::FloatType),         A::create(3, 2, QSGGeometry::FloatType),
        A::create(4, 4, QSGGeometry::UnsignedByteType), A::create(5, 4, QSGGeometry::UnsignedByteType),
    };
    static const QSGGeometry::AttributeSet set = {6, sizeof(Corner), all};
    return set;
}

class CardShader : public QSGMaterialShader {
public:
    CardShader() {
        setShaderFileName(VertexStage, ":/shaders/card.vert.qsb");
        setShaderFileName(FragmentStage, ":/shaders/card.frag.qsb");
    }

    bool updateUniformData(RenderState &state, QSGMaterial *, QSGMaterial *) override {
        char *to = state.uniformData()->data();
        const QMatrix4x4 matrix = state.combinedMatrix();
        memcpy(to, matrix.constData(), 64);
        const float opacity = state.opacity();
        memcpy(to + 64, &opacity, 4);
        const float scale = state.modelViewMatrix()(0, 0) * state.devicePixelRatio();
        memcpy(to + 68, &scale, 4);
        return true;
    }
};

class CardMaterial : public QSGMaterial {
public:
    CardMaterial() {
        // Each piece keeps its own memory on the card: joined ones would be written again with every move.
        setFlag(QSGMaterial::Flags(Blending | NoBatching));
    }
    QSGMaterialType *type() const override {
        static QSGMaterialType one;
        return &one;
    }
    QSGMaterialShader *createShader(QSGRendererInterface::RenderMode) const override { return new CardShader; }
    int compare(const QSGMaterial *) const override { return 0; }
};

struct Words {
    QSGTransformNode *node;
    uint64_t id;
};

class GraphNode : public QSGTransformNode {
public:
    GraphNode() {
        for (QSGNode *n : {static_cast<QSGNode *>(&shapes), static_cast<QSGNode *>(&far), static_cast<QSGNode *>(&words)}) {
            n->setFlag(OwnedByParent, false);
            appendChildNode(n);
        }
    }

    ~GraphNode() override {
        removeAllChildNodes();
        for (auto &[id, node] : pieces)
            delete node;
    }

    void setPieces(const Graph &graph) {
        std::unordered_map<uint64_t, QSGGeometryNode *> now;
        shapes.removeAllChildNodes();
        far.removeAllChildNodes();
        for (size_t i = 0; i < graph.pieces(); i++) {
            const uint64_t id = graph.piece_id(i);
            auto old = pieces.find(id);
            QSGGeometryNode *node;
            if (old != pieces.end()) {
                node = old->second;
                pieces.erase(old);
            } else {
                auto vertices = graph.vertices(i);
                auto indices = graph.indices(i);
                auto *shape = new QSGGeometry(corners(), int(vertices.size() / sizeof(Corner)), int(indices.size()),
                                              QSGGeometry::UnsignedIntType);
                shape->setDrawingMode(QSGGeometry::DrawTriangles);
                memcpy(shape->vertexData(), vertices.data(), vertices.size());
                memcpy(shape->indexData(), indices.data(), indices.size() * 4);
                node = new QSGGeometryNode;
                node->setFlag(OwnedByParent, false);
                node->setGeometry(shape);
                node->setFlag(OwnsGeometry);
                node->setMaterial(&material);
            }
            (graph.piece_far(i) ? static_cast<QSGNode &>(far) : shapes).appendChildNode(node);
            now.emplace(id, node);
        }
        for (auto &[id, node] : pieces)
            delete node;
        pieces = std::move(now);
    }

    // Writes on the cards in sight. False when there was no time for all of them.
    bool write(QQuickWindow *window, const Graph &graph, const QRectF &sight) {
        QElapsedTimer clock;
        clock.start();
        const size_t many = graph.cards();
        if (written.size() > many) {
            for (size_t i = many; i < written.size(); i++)
                erase(written[i]);
        }
        written.resize(many, {nullptr, 0});
        const bool tidy = alive > 4000;
        bool all = true;
        for (size_t i = 0; i < many; i++) {
            const auto box = graph.card_box(i);
            Words &on = written[i];
            if (!sight.intersects(QRectF(box[0], box[1], box[2], box[3]))) {
                if (tidy)
                    erase(on);
                continue;
            }
            const uint64_t id = graph.card_id(i);
            if (!on.node || on.id != id) {
                if (clock.nsecsElapsed() > 3'000'000) {
                    all = false;
                } else {
                    erase(on);
                    on = {make(window, graph, i), id};
                    words.appendChildNode(on.node);
                    alive++;
                }
            }
            if (on.node) {
                QMatrix4x4 place;
                place.translate(box[0], box[1]);
                if (on.node->matrix() != place)
                    on.node->setMatrix(place);
            }
        }
        return all;
    }

    void showWords(bool on) {
        words.setOpacity(on ? 1 : 0);
        far.setOpacity(on ? 0 : 1);
    }

    uint64_t version = 0;

private:
    void erase(Words &on) {
        if (!on.node)
            return;
        delete on.node;
        on.node = nullptr;
        alive--;
    }

    static QSGTransformNode *make(QQuickWindow *window, const Graph &graph, size_t card) {
        static const QFont plain = [] { QFont f; f.setPixelSize(12); return f; }();
        static const QFont strong = [] { QFont f; f.setPixelSize(13); f.setWeight(QFont::DemiBold); return f; }();
        static const QFontMetricsF plainSize(plain), strongSize(strong);
        auto *node = new QSGTransformNode;
        QSGTextNode *text = window->createTextNode();
        text->setRenderType(QSGTextNode::QtRendering); // looks the same at every zoom
        for (size_t i = 0; i < graph.lines(card); i++) {
            const Line line = graph.line(card, i);
            QString said = QString::fromUtf8(line.text.data(), line.text.size());
            const auto &size = line.title ? strongSize : plainSize;
            QTextLayout layout(said, line.title ? strong : plain);
            layout.beginLayout();
            QTextLine row = layout.createLine();
            layout.endLayout();
            if (row.naturalTextWidth() > line.width) {
                layout.setText(size.elidedText(said, Qt::ElideRight, line.width));
                layout.beginLayout();
                row = layout.createLine();
                layout.endLayout();
            }
            const qreal x = line.right ? line.at[0] - row.naturalTextWidth() : line.at[0];
            text->setColor(QColor::fromRgba(line.color));
            text->addTextLayout(QPointF(x, line.at[1] - size.height() / 2), &layout);
        }
        node->appendChildNode(text);
        return node;
    }

    CardMaterial material;
    QSGNode shapes;
    QSGOpacityNode far, words;
    std::unordered_map<uint64_t, QSGGeometryNode *> pieces;
    std::vector<Words> written;
    size_t alive = 0;
};

} // namespace

View3D::View3D(QQuickItem *parent) : QQuickItem(parent) {
    setFlag(ItemHasContents);
}

QSGNode *View3D::updatePaintNode(QSGNode *old, UpdatePaintNodeData *) {
    auto *node = static_cast<PictureNode *>(old);
    if (width() < 1 || height() < 1) {
        delete node;
        return nullptr;
    }
    if (!node)
        node = new PictureNode(window());
    // Whole pixels of the screen, also at 125%: one of the picture's for each of them.
    const qreal scale = window()->effectiveDevicePixelRatio();
    const QPointF corner = mapToScene(QPointF()) * scale;
    node->size = (size() * scale).toSize();
    node->setRect(QRectF((QPointF(corner.toPoint()) - corner) / scale, QSizeF(node->size) / scale));
    return node;
}

NodeGraph::NodeGraph(QQuickItem *parent) : QQuickItem(parent) {
    setFlag(ItemHasContents);
    connect(this, &NodeGraph::moved, this, &QQuickItem::update);
}

QSGNode *NodeGraph::updatePaintNode(QSGNode *old, UpdatePaintNodeData *) {
    auto *node = static_cast<GraphNode *>(old);
    if (!node)
        node = new GraphNode;
    const rust::Box<Graph> now = graph();
    if (node->version != now->version()) {
        node->version = now->version();
        node->setPieces(*now);
    }
    QMatrix4x4 matrix;
    matrix.scale(zoom);
    matrix.translate(-fromX, -fromY);
    node->setMatrix(matrix);
    const bool readable = zoom >= 0.35;
    node->showWords(readable);
    if (readable && !node->write(window(), *now, QRectF(fromX, fromY, width() / zoom, height() / zoom)))
        QMetaObject::invokeMethod(this, &QQuickItem::update, Qt::QueuedConnection);
    return node;
}
