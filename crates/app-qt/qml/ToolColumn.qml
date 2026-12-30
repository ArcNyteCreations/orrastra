// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import orrastra

Rectangle {
    id: tools
    property real room // it scrolls when there is no more
    color: Theme.panel
    radius: 6
    width: Theme.bar
    height: Math.min(room, column.height + 12)

    Flickable {
        id: flick
        anchors { fill: parent; topMargin: 6; bottomMargin: 6 }
        contentHeight: column.height
        clip: true
        interactive: contentHeight > height
        boundsBehavior: Flickable.StopAtBounds
        Column {
            id: column
            x: 6
            spacing: 4
            Repeater {
                model: [["restrict_select_off", "Select: click, or drag a box"], ["empty_arrows", "Move with handles"], ["con_rotlike", "Rotate with handles"]]
                Press {
                    required property var modelData
                    required property int index
                    width: 36; height: 36; size: 20
                    picture: modelData[0]
                    help: modelData[1]
                    key: ["", "G", "R"][index]
                    lit: App.tool === index
                    onClicked: App.pickTool(index)
                }
            }
            Rectangle { width: 36; height: 1; color: Theme.line }
            Repeater {
                model: Commands.all.filter(c => c.icon && c.id !== "move" && c.id !== "rotate")
                Press {
                    required property var modelData
                    readonly property string why: (App.version, App.refuses(modelData.id))
                    width: 36; height: 36; size: 20
                    picture: Theme.icons[modelData.icon]
                    help: modelData.name + ": " + (why || modelData.help)
                    key: modelData.key
                    tint: why ? Theme.off : Theme.text
                    onClicked: App.run(modelData.id)
                }
            }
        }
    }
}
