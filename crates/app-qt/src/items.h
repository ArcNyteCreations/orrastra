// SPDX-License-Identifier: GPL-3.0-or-later
// The two things in the window that are not made of Qt's ready items.
#pragma once
#include <QtQuick/QQuickItem>

// The 3D view's picture. Our own code draws it, on the card that Qt draws with too (pictures.rs).
class View3D : public QQuickItem {
    Q_OBJECT
public:
    explicit View3D(QQuickItem *parent = nullptr);

protected:
    QSGNode *updatePaintNode(QSGNode *old, UpdatePaintNodeData *) override;
};

// The cards and wires of the node editor. The shapes come ready from a job (graph.rs) and stay on the card, so moving or
// zooming changes one matrix, whatever the number of nodes. Words are made for what is in sight, a few in each picture.
class NodeGraph : public QQuickItem {
    Q_OBJECT
    // where the corner of the item lies among the cards, and pixels to one unit
    Q_PROPERTY(qreal fromX MEMBER fromX NOTIFY moved)
    Q_PROPERTY(qreal fromY MEMBER fromY NOTIFY moved)
    Q_PROPERTY(qreal zoom MEMBER zoom NOTIFY moved)
public:
    explicit NodeGraph(QQuickItem *parent = nullptr);

Q_SIGNALS:
    void moved();

protected:
    QSGNode *updatePaintNode(QSGNode *old, UpdatePaintNodeData *) override;

private:
    qreal fromX = 0, fromY = 0, zoom = 1;
};
