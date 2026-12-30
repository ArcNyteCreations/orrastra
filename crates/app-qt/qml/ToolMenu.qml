// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Controls.Basic
import orrastra

// One menu, made from the list of tools.
Menu {
    id: menu
    property string from: title
    readonly property var all: Commands.all.filter(c => c.menu === from)
    topPadding: 4
    bottomPadding: 4
    implicitWidth: 270
    background: Rectangle { color: Theme.panel; border.color: Theme.strong; radius: Theme.round }

    Instantiator {
        model: menu.all.reduce((to, c, i) => to.concat(i && menu.all[i - 1].group !== c.group ? [null, c] : [c]), [])
        delegate: MenuItem {
            id: item
            required property var modelData
            readonly property bool gap: !modelData
            readonly property string why: gap || !menu.visible ? "" : (App.version, App.refuses(modelData.id))
            text: gap ? "" : modelData.name
            enabled: !gap && !why
            implicitHeight: gap ? 9 : 28
            height: implicitHeight
            leftPadding: 30
            rightPadding: 12
            onTriggered: App.run(modelData.id)
            contentItem: Item {
                Rectangle { visible: item.gap; anchors.verticalCenter: parent.verticalCenter; x: -20; width: parent.width + 24; height: 1; color: Theme.line }
                Text { text: item.text; color: item.enabled ? Theme.text : Theme.off; anchors.verticalCenter: parent.verticalCenter }
                Text { text: item.gap ? "" : item.modelData.key; color: Theme.faint; anchors { right: parent.right; verticalCenter: parent.verticalCenter } }
            }
            background: Rectangle {
                x: 4; width: item.width - 8; radius: 3
                color: item.highlighted && item.enabled ? Theme.row : "transparent"
                Rectangle { x: 8; anchors.verticalCenter: parent.verticalCenter; width: 8; height: 8; radius: 4; color: Theme.amber; visible: !item.gap && menu.visible && Commands.on(item.modelData.id) }
            }
            arrow: null
            indicator: null
            Tip { visible: item.hovered && text; text: item.gap ? "" : item.why || item.modelData.help; x: menu.width; y: 0 }
        }
        onObjectAdded: (index, item) => menu.insertItem(index, item)
        onObjectRemoved: (index, item) => menu.removeItem(item)
    }
}
