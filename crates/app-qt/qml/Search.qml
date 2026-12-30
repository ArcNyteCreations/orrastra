// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Controls.Basic
import orrastra

// Finds any tool.
Popup {
    id: search
    property var found: visible ? (App.version, JSON.parse(App.find(entry.text))) : []
    parent: Overlay.overlay
    x: Math.round((parent.width - width) / 2)
    y: Math.round(parent.height * 0.16)
    width: 520
    height: Math.min(60 + list.contentHeight + 8, 480)
    padding: 10
    modal: true
    dim: false
    focus: true
    visible: App.searching
    onClosed: { App.stopSearch(); root.rest() }
    onOpened: { entry.text = ""; entry.forceActiveFocus() }
    background: Rectangle { color: Theme.panel; border.color: Theme.strong; radius: 6 }
    function go(i) {
        const line = found[i]
        if (!line || line.why)
            return
        const text = entry.text
        search.close()
        App.runFound(text, i)
    }
    Entry {
        id: entry
        width: parent.width
        height: 34
        font.pixelSize: Theme.large
        placeholderText: "Search tools and nodes"
        Accessible.name: placeholderText
        onTextChanged: list.currentIndex = 0
        Keys.onDownPressed: list.currentIndex = Math.min(list.count - 1, list.currentIndex + 1)
        Keys.onUpPressed: list.currentIndex = Math.max(0, list.currentIndex - 1)
        onAccepted: search.go(list.currentIndex)
    }
    ListView {
        id: list
        anchors { top: entry.bottom; topMargin: 6; left: parent.left; right: parent.right; bottom: parent.bottom }
        clip: true
        model: search.found
        currentIndex: 0
        highlightMoveDuration: 0
        boundsBehavior: Flickable.StopAtBounds
        ScrollBar.vertical: Scroll { }
        onCurrentItemChanged: if (search.opened && currentItem) entry.Accessible.announce(currentItem.modelData.name)
        delegate: Rectangle {
            id: line
            required property var modelData
            required property int index
            width: list.width
            height: 30
            radius: 3
            color: ListView.isCurrentItem ? Theme.row : "transparent"
            Accessible.role: Accessible.ListItem
            Accessible.name: modelData.name
            Accessible.onPressAction: search.go(index)
            Text { id: named; x: 10; anchors.verticalCenter: parent.verticalCenter; text: line.modelData.name; color: line.modelData.why ? Theme.off : Theme.text }
            Text {
                anchors { left: named.right; leftMargin: 14; right: key.left; rightMargin: 10; verticalCenter: parent.verticalCenter }
                text: line.modelData.why || line.modelData.help
                color: Theme.off
                elide: Text.ElideRight
                font.pixelSize: Theme.small
            }
            Text { id: key; anchors { right: parent.right; rightMargin: 14; verticalCenter: parent.verticalCenter } text: line.modelData.key; color: Theme.faint }
            MouseArea { anchors.fill: parent; hoverEnabled: true; onPositionChanged: list.currentIndex = line.index; onClicked: search.go(line.index) }
        }
    }
}
