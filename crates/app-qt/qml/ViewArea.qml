// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Layouts
import orrastra.items
import orrastra

// The 3D view, with its few controls over it.
Item {
    id: area
    readonly property bool over: hand.containsMouse
    clip: true
    onWidthChanged: App.viewSize(width, height)
    onHeightChanged: App.viewSize(width, height)

    View3D {
        id: view
        anchors.fill: parent
        Accessible.role: Accessible.Graphic
        Accessible.name: "3D view, " + (App.pickedCount ? App.picked + " is picked" : "nothing is picked")
        Connections { target: App; function onViewChanged() { view.update() } }
    }
    Handles { anchors.fill: parent }

    MouseArea {
        id: hand
        anchors.fill: parent
        hoverEnabled: true
        acceptedButtons: Qt.LeftButton | Qt.MiddleButton | Qt.RightButton
        property point from
        onPressed: mouse => {
            root.rest()
            from = Qt.point(mouse.x, mouse.y)
            const tool = App.viewPress(mouse.x, mouse.y, mouse.button, mouse.modifiers)
            band.may = mouse.button === Qt.LeftButton && !tool && !App.hint
        }
        onPositionChanged: mouse => {
            App.viewMove(mouse.x, mouse.y, mouse.modifiers)
            if (band.may && pressedButtons & Qt.LeftButton && Math.hypot(mouse.x - from.x, mouse.y - from.y) > 4)
                band.on = true
            band.to = Qt.point(mouse.x, mouse.y)
        }
        onReleased: mouse => {
            if (band.on)
                App.viewBox(band.x, band.y, band.width, band.height, mouse.modifiers)
            App.viewRelease(mouse.x, mouse.y, mouse.modifiers)
            band.on = band.may = false
        }
        onWheel: wheel => App.viewWheel(wheel.angleDelta.y / 120)
        cursorShape: App.hint ? Qt.SizeAllCursor : Qt.ArrowCursor
        Band { id: band; property bool may; property bool on; visible: on; from: hand.from }
    }

    RowLayout {
        id: head
        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 8; leftMargin: App.tools ? 64 : 8 }
        spacing: 2
        MenuStrip {
            overView: true
            ToolMenu { title: "View" }
            ToolMenu { title: "Select" }
            ToolMenu { title: "Add" }
            ToolMenu { title: "Object" }
        }
        Item { Layout.fillWidth: true }
        Repeater {
            model: [["toggle_grid", "grid"], ["view_flat", "view_perspective"], ["shade_solid", "shading_solid"], ["shade_color", "shading_texture"]]
            Press {
                required property var modelData
                readonly property var command: Commands.byId[modelData[0]]
                picture: modelData[1]
                help: command.help
                key: command.key
                lit: Commands.on(modelData[0])
                quiet: true
                onClicked: App.run(modelData[0])
            }
        }
    }
    Text {
        anchors { left: head.left; top: head.bottom; leftMargin: 10; topMargin: 2 }
        text: (App.flat ? "Orthographic" : "Perspective") + "\n" + App.name + (App.pickedCount ? "  |  " + App.picked + (App.pickedCount > 1 ? "  and " + (App.pickedCount - 1).toLocaleString(Qt.locale("en"), "f", 0) + " more" : "") : "")
        color: Theme.text
        style: Text.Raised
        styleColor: "#a0000000"
        lineHeight: 1.15
    }
    Column {
        anchors { right: parent.right; top: head.bottom; margins: 10 }
        spacing: 6
        AxisBall { }
        Repeater {
            model: [["viewzoom", "Drag to zoom"], ["empty_arrows", "Drag to move the view"], ["zoom_all", "Show everything"]]
            Rectangle {
                id: knob
                required property var modelData
                required property int index
                width: 34; height: 34; radius: 17
                anchors.horizontalCenter: parent.horizontalCenter
                color: touch.containsMouse ? Theme.button : "#90202020"
                Accessible.role: Accessible.Button
                Accessible.name: modelData[1]
                Icon { anchors.centerIn: parent; source: "qrc:/icons/" + knob.modelData[0] + ".svg" }
                MouseArea {
                    id: touch
                    anchors.fill: parent
                    hoverEnabled: true
                    property point last
                    onPressed: mouse => last = Qt.point(mouse.x, mouse.y)
                    onPositionChanged: mouse => {
                        if (!pressed)
                            return
                        const dx = mouse.x - last.x, dy = mouse.y - last.y
                        last = Qt.point(mouse.x, mouse.y)
                        if (knob.index === 0)
                            App.viewWheel(-dy / 20)
                        else if (knob.index === 1)
                            App.viewPan(dx / area.height, dy / area.height)
                    }
                    onClicked: if (knob.index === 2) App.run("frame_all")
                }
                Tip { visible: touch.containsMouse && !touch.pressed; text: knob.modelData[1] }
            }
        }
    }
    ToolColumn { visible: App.tools; x: 8; y: 8; room: area.height - 16 }

    // What a drag has come to.
    Rectangle {
        visible: App.hint
        anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: 16 }
        color: "#d01c1c1c"
        radius: Theme.round
        width: hintText.width + 28
        height: 34
        Text { id: hintText; anchors.centerIn: parent; text: App.hint; color: Theme.value; font.features: { "tnum": 1 } }
    }
    Notice { anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: 60 } }
}
