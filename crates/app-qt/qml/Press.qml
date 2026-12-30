// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Controls.Basic
import orrastra

// Every button: an icon, a word, or both.
AbstractButton {
    id: button
    property string picture
    property string help
    property string key
    property bool lit // it is on
    property bool plain: true // no fill of its own
    property bool quiet // a line under it when it is on, instead of a box
    property color tint: enabled ? Theme.text : Theme.off
    property int size: 18
    implicitHeight: Theme.line1
    implicitWidth: Math.max(implicitHeight, row.implicitWidth + (text ? 20 : 0))
    focusPolicy: Qt.TabFocus
    hoverEnabled: true
    Accessible.name: text || help
    Accessible.description: text ? help : ""
    Accessible.checkable: checkable
    Accessible.checked: lit
    Keys.onReturnPressed: click()
    Keys.onEnterPressed: click()
    contentItem: Item {
        Row {
            id: row
            anchors.centerIn: parent
            spacing: 6
            Icon {
                visible: button.picture
                source: button.picture ? "qrc:/icons/" + button.picture + ".svg" : ""
                size: button.size
                color: button.tint
                anchors.verticalCenter: parent.verticalCenter
            }
            Text {
                visible: button.text
                text: button.text
                color: button.tint
                anchors.verticalCenter: parent.verticalCenter
            }
        }
    }
    background: Rectangle {
        radius: Theme.round
        color: button.lit && !button.quiet ? Theme.amberFill : button.down ? Theme.strong : button.hovered && button.enabled
            ? (button.plain ? Theme.hover : Theme.buttonHover) : button.plain ? "transparent" : Theme.button
        border.width: button.lit && !button.quiet || button.visualFocus ? 1 : 0
        border.color: Theme.amber
        Rectangle { visible: button.lit && button.quiet; anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom } width: 18; height: 2; color: Theme.amber }
    }
    Tip { visible: button.hovered && !button.down && text; text: button.help; key: button.key }
}
