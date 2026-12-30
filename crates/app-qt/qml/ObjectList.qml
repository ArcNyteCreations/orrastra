// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Controls.Basic
import orrastra

ListView {
    id: list
    clip: true
    reuseItems: true
    boundsBehavior: Flickable.StopAtBounds
    interactive: false // a drag of the mouse is not for scrolling; the wheel is
    activeFocusOnTab: true
    keyNavigationEnabled: false
    ScrollBar.vertical: Scroll { }
    WheelHandler { onWheel: e => list.contentY = Math.max(0, Math.min(list.contentHeight - list.height, list.contentY - e.angleDelta.y * 0.8)) }
    Accessible.role: Accessible.List
    Accessible.name: "Objects"
    property int editing: -1
    property Item typing // the name that is being typed
    Keys.onUpPressed: e => App.stepRow(-1, e.modifiers)
    Keys.onDownPressed: e => App.stepRow(1, e.modifiers)

    model: LongList { id: rows }
    Component.onCompleted: rows.renew()
    Connections {
        target: App
        function onObjectsChangedAll() {
            const at = list.typing
            if (at && (at.opened !== App.opened || App.objectRow(at.node) !== list.editing))
                at.finish(true)
            rows.renew()
        }
        function onShowRow(row) { list.positionViewAtIndex(row, ListView.Contain) }
    }
    delegate: Rectangle {
        id: line
        required property int index
        required property string label
        required property string node
        required property bool light
        required property bool picked
        required property bool last
        required property bool inView
        required property bool inRender
        width: list.width
        height: 28
        color: picked ? Theme.row : touch.containsMouse ? "#363636" : index % 2 ? "#2e2e2e" : "transparent"
        Accessible.role: Accessible.ListItem
        Accessible.name: label + (light ? ", light" : "") + (inView ? "" : ", hidden")
        Accessible.selected: picked
        Accessible.selectable: true
        Accessible.onPressAction: App.pickRow(index, 0)
        ListView.onPooled: if (list.editing === index) list.typing?.finish(true)

        Rectangle { visible: line.last; width: 3; height: parent.height; color: Theme.amber }
        MouseArea {
            id: touch
            anchors.fill: parent
            hoverEnabled: true
            onPressed: mouse => { list.forceActiveFocus(); App.pickRow(line.index, mouse.modifiers) }
            onDoubleClicked: if (!line.light) list.editing = line.index
        }
        Icon {
            x: 12
            anchors.verticalCenter: parent.verticalCenter
            size: 16
            source: line.light ? "qrc:/icons/outliner_ob_light.svg" : "qrc:/icons/mesh_cube.svg"
            color: line.light ? Theme.lamp : Theme.shape
        }
        Text {
            anchors { left: parent.left; leftMargin: 36; right: marks.left; verticalCenter: parent.verticalCenter }
            text: line.label
            elide: Text.ElideRight
            color: line.inView ? Theme.text : Theme.off
        }
        Row {
            id: marks
            anchors { right: parent.right; rightMargin: 12 }
            Repeater {
                model: 2
                Item {
                    id: mark
                    required property int index
                    readonly property bool on: index ? line.inRender : line.inView
                    width: 28
                    height: 28
                    Accessible.role: Accessible.CheckBox
                    Accessible.name: (index ? "Show in renders: " : "Show in the view: ") + line.label
                    Accessible.checked: on
                    Accessible.onToggleAction: App.toggleRow(line.index, index === 1)
                    Icon {
                        anchors.centerIn: parent
                        size: 16
                        source: mark.index ? (mark.on ? "qrc:/icons/restrict_render_off.svg" : "qrc:/icons/restrict_render_on.svg") : mark.on ? "qrc:/icons/hide_off.svg" : "qrc:/icons/hide_on.svg"
                        color: over.containsMouse ? Theme.value : mark.on ? Theme.dim : "#666666"
                        opacity: mark.on ? 1 : 0.6
                    }
                    MouseArea { id: over; anchors.fill: parent; hoverEnabled: true; onClicked: App.toggleRow(line.index, mark.index === 1) }
                    Tip { visible: over.containsMouse; text: mark.index ? "Show in renders" : "Show in the view" }
                }
            }
        }
        Loader {
            active: list.editing === line.index
            anchors { left: parent.left; leftMargin: 30; right: marks.left; verticalCenter: parent.verticalCenter }
            sourceComponent: Entry {
                id: typed
                property string node
                property int opened
                property string was
                property bool done
                function finish(keep) {
                    if (done)
                        return
                    done = true
                    if (keep && text !== was && opened === App.opened)
                        App.rename(node, text)
                    list.typing = null
                    list.editing = -1
                }
                height: 24
                Accessible.name: "Name"
                Component.onCompleted: {
                    node = line.node
                    opened = App.opened
                    text = was = line.label
                    list.typing = typed
                    forceActiveFocus()
                    selectAll()
                }
                onAccepted: { finish(true); list.forceActiveFocus() }
                Keys.onEscapePressed: { finish(false); list.forceActiveFocus() }
                onActiveFocusChanged: if (!activeFocus) finish(true)
            }
        }
    }
}
