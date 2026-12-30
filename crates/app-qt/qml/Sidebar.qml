// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import orrastra

Rectangle {
    id: side
    property real part: 0.42 // of the height, for the objects
    property alias settings: settings
    color: Theme.panel
    radius: 6

    Entry {
        id: search
        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 8 }
        height: 30
        placeholderText: "Search Objects"
        Accessible.name: placeholderText
        onTextChanged: App.filter(text)
        Keys.onEscapePressed: { text = ""; root.rest() }
    }
    Text {
        id: many
        anchors { left: parent.left; right: parent.right; top: search.bottom; leftMargin: 14; topMargin: 8 }
        readonly property string all: App.objects.toLocaleString(Qt.locale("en"), "f", 0)
        text: search.text ? "Found of " + all + " objects" : all + (App.objects === 1 ? " object" : " objects")
        color: Theme.dim
        font.pixelSize: Theme.small
    }
    ObjectList {
        id: objects
        anchors { left: parent.left; right: parent.right; top: many.bottom; topMargin: 6; bottom: edge.top }
    }
    Splitter {
        id: edge
        upright: false
        width: parent.width
        height: 8
        y: Math.round(Math.max(140, Math.min(side.height - 140, side.height * side.part)))
        property real was
        onBegan: was = y
        onMoved: by => side.part = (was + by) / side.height
    }
    Row {
        id: head
        anchors { left: parent.left; right: parent.right; top: edge.bottom; margins: 14; topMargin: 6 }
        height: 28
        spacing: 8
        Icon { anchors.verticalCenter: parent.verticalCenter; source: "qrc:/icons/mesh_cube.svg"; color: Theme.shape; visible: App.pickedCount > 0 }
        Text {
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width - 40
            text: App.pickedCount ? App.picked : "Nothing is picked"
            color: App.pickedCount ? Theme.value : Theme.faint
            font { pixelSize: Theme.large; weight: App.pickedCount ? Font.DemiBold : Font.Normal }
            elide: Text.ElideRight
        }
    }
    Settings {
        id: settings
        anchors { left: parent.left; right: parent.right; top: head.bottom; bottom: parent.bottom; bottomMargin: 6 }
    }
}
