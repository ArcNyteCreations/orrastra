// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Layouts
import orrastra

Rectangle {
    color: Theme.header
    radius: 6
    implicitHeight: Theme.bar

    RowLayout {
        anchors { fill: parent; leftMargin: 8; rightMargin: 8 }
        spacing: 2
        MenuStrip {
            ToolMenu { title: "File" }
            ToolMenu { title: "Edit" }
            ToolMenu { title: "Script" }
            ToolMenu { title: "Window" }
        }
        Text {
            text: App.name
            color: Theme.value
            font { pixelSize: Theme.large; weight: Font.DemiBold }
            elide: Text.ElideMiddle
            Layout.leftMargin: 10
            Layout.maximumWidth: 260
        }
        Rectangle { implicitWidth: 8; implicitHeight: 8; color: App.changed ? Theme.amber : Theme.saved; Layout.leftMargin: 6 }
        Text { text: App.changed ? "not saved" : "saved"; color: Theme.dim; Layout.leftMargin: 2 }
        Item { Layout.fillWidth: true }
        Press { picture: "loop_back"; help: App.undo ? "Undo " + App.undo : "There is nothing to undo"; key: "Ctrl+Z"; enabled: App.undo; onClicked: App.run("undo") }
        Press { picture: "loop_forwards"; help: App.redo ? "Redo " + App.redo : "There is nothing to redo"; key: "Ctrl+Shift+Z"; enabled: App.redo; onClicked: App.run("redo") }
        Press { picture: "viewzoom"; help: "Find any tool by name"; key: "Ctrl+K"; onClicked: App.run("search") }
    }
    Row {
        anchors.centerIn: parent
        spacing: 4
        visible: parent.width > 860
        Repeater {
            model: ["go_layout", "go_modeling", "go_shading"]
            Press {
                required property string modelData
                required property int index
                text: Commands.byId[modelData].name
                lit: App.workspace === index
                onClicked: App.run(modelData)
                Accessible.role: Accessible.PageTab
            }
        }
    }
}
