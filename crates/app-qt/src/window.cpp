// SPDX-License-Identifier: GPL-3.0-or-later
#include "orrastra-qt/src/window.h"
#include "orrastra-qt/src/glue.cxx.h"
#include "orrastra-qt/src/items.h"

#include <QtCore/QPointer>
#include <QtCore/QRunnable>
#include <QtCore/QTimer>
#include <QtCore/QtPlugin>
#include <QtGui/QFont>
#include <QtGui/QFontDatabase>
#include <QtGui/QGuiApplication>
#include <QtGui/QStyleHints>
#include <QtGui/QVulkanInstance>
#include <QtQml/QQmlApplicationEngine>
#include <QtQuick/QQuickGraphicsConfiguration>
#include <QtQuick/QQuickGraphicsDevice>
#include <QtQuick/QQuickWindow>
#include <QtQuickControls2/QQuickStyle>
#include <qpa/qwindowsysteminterface.h>

#include <atomic>
#include <utility>

namespace {
QPointer<QQuickWindow> window;

// Pictures that Qt's drawing thread took up, and how many of them it is done with. While it is at work the window's thread
// would wait for it to begin the next one, and stand still as long as the card needs; so the next is asked for when this is done.
std::atomic<unsigned> begun, done;

class Hand : public QObject {
public:
    Hand() {
        late.setInterval(500);
        connect(&late, &QTimer::timeout, this, &Hand::ask);
    }

    void next() {
        if (done != begun)
            return;
        late.stop();
        if (std::exchange(wanted, false) && window)
            window->requestUpdate();
    }

private:
    QTimer late;
    bool wanted = false;

    // A picture can be given up without a word, as when the window is hidden. What the drawing thread is asked here runs
    // when it is free, so then nothing is left to wait for.
    void ask() {
        auto free = [this] {
            done = begun.load();
            QMetaObject::invokeMethod(this, &Hand::next, Qt::QueuedConnection);
        };
        if (window && window->isExposed())
            window->scheduleRenderJob(QRunnable::create(free), QQuickWindow::NoStage);
        else
            free();
    }

    bool eventFilter(QObject *, QEvent *event) override {
        switch (event->type()) {
        case QEvent::UpdateRequest:
            if (done == begun)
                break;
            wanted = true;
            if (!late.isActive())
                late.start();
            return true;
        // Anything the hand does counts from here until the picture that shows it.
        case QEvent::MouseMove:
            if (!static_cast<QMouseEvent *>(event)->buttons())
                break;
            [[fallthrough]];
        case QEvent::MouseButtonPress:
        case QEvent::MouseButtonRelease:
        case QEvent::Wheel:
        case QEvent::KeyPress:
        case QEvent::InputMethod:
            by_hand();
            window->update();
            break;
        default:
            break;
        }
        return false;
    }
};
} // namespace

rust::String begin() {
    static int count = 1;
    static char name[] = "orrastra", *names[] = {name, nullptr};
    qputenv("QSG_RENDER_LOOP", "threaded"); // so the window's thread never waits for the card
    QQuickWindow::setGraphicsApi(QSGRendererInterface::Vulkan);
    QQuickWindow::setTextRenderType(QQuickWindow::NativeTextRendering);
    QQuickStyle::setStyle("Basic");
    new QGuiApplication(count, names);
    QGuiApplication::setApplicationName("Orrastra");
    for (const char *file : {"Inter-Regular", "Inter-SemiBold", "JetBrainsMono"})
        QFontDatabase::addApplicationFont(QString(":/fonts/%1.ttf").arg(file));
    QFont font("Inter");
    font.setPixelSize(13);
    QGuiApplication::setFont(font);
    QGuiApplication::styleHints()->setColorScheme(Qt::ColorScheme::Dark); // the frame of the window, and the system's dialogs
    qmlRegisterType<View3D>("orrastra.items", 1, 0, "View3D");
    qmlRegisterType<NodeGraph>("orrastra.items", 1, 0, "NodeGraph");
    return QGuiApplication::platformName().toStdString();
}

bool show(const Device &device) {
    // Our instance and device, which Qt may use and not destroy. They outlive everything here.
    QVulkanInstance vulkan;
    vulkan.setVkInstance(reinterpret_cast<VkInstance>(device.instance));
    vulkan.setApiVersion(QVersionNumber(1, 3));
    if (!vulkan.create())
        return false;
    Hand hand;
    QQmlApplicationEngine engine;
    engine.loadFromModule("orrastra", "Main");
    if (engine.rootObjects().isEmpty())
        return false;
    window = qobject_cast<QQuickWindow *>(engine.rootObjects().first());
    window->setVulkanInstance(&vulkan);
    window->setGraphicsDevice(QQuickGraphicsDevice::fromDeviceObjects(
        reinterpret_cast<VkPhysicalDevice>(device.physical), reinterpret_cast<VkDevice>(device.device), int(device.family)));
    window->installEventFilter(&hand);
    // These come from Qt's drawing thread; the window's thread waits during the first.
    QObject::connect(window, &QQuickWindow::beforeSynchronizing, window, [] { ++begun; picture_sent(); }, Qt::DirectConnection);
    QObject::connect(window, &QQuickWindow::frameSwapped, window, [&hand] {
        picture_handed();
        done = begun.load();
        QMetaObject::invokeMethod(&hand, &Hand::next, Qt::QueuedConnection);
    }, Qt::DirectConnection);
    QObject::connect(window, &QQuickWindow::sceneGraphInvalidated, window, [] { drawing_ends(); }, Qt::DirectConnection);
    window->show();
    QGuiApplication::exec();
    return true;
}

void end() {
    delete qApp;
}

void mouse(double x, double y, int button, bool down, bool moves) {
    static Qt::MouseButtons held;
    auto which = Qt::MouseButton(button);
    if (!moves)
        held.setFlag(which, down);
    auto type = moves ? QEvent::MouseMove : down ? QEvent::MouseButtonPress : QEvent::MouseButtonRelease;
    QPointF at(x, y);
    if (window)
        QWindowSystemInterface::handleMouseEvent(window, at, window->mapToGlobal(at), held, moves ? Qt::NoButton : which, type);
}

void type_text(rust::Str text) {
    if (!window)
        return;
    for (QChar c : QString::fromUtf8(text.data(), text.size())) {
        int key = c == '\b' ? int(Qt::Key_Backspace) : c.toUpper().unicode();
        for (auto type : {QEvent::KeyPress, QEvent::KeyRelease})
            QWindowSystemInterface::handleKeyEvent(window, type, key, Qt::NoModifier, QString(c));
    }
}
