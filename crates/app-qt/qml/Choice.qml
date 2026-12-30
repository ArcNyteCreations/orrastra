// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Controls.Basic
import orrastra

ComboBox {
    id: box
    function words(id) { return String(id).split("_").map(w => w.charAt(0).toUpperCase() + w.slice(1)).join(" ") }
    implicitHeight: 26
    leftPadding: 8
    font.pixelSize: Theme.normal
    contentItem: Text { text: box.words(box.displayText); color: Theme.value; verticalAlignment: Text.AlignVCenter; elide: Text.ElideRight }
    indicator: Icon { x: box.width - width - 6; anchors.verticalCenter: parent.verticalCenter; size: 14; source: "qrc:/icons/tria_down.svg"; color: Theme.dim }
    background: Rectangle { color: box.hovered ? "#292929" : Theme.field; radius: Theme.round; border.color: box.activeFocus ? Theme.amber : Theme.line }
    delegate: ItemDelegate {
        id: one
        required property string modelData
        required property int index
        width: box.width
        height: 28
        highlighted: box.highlightedIndex === index
        contentItem: Text { text: box.words(one.modelData); color: Theme.text; verticalAlignment: Text.AlignVCenter }
        background: Rectangle { color: one.highlighted ? Theme.row : "transparent" }
        Accessible.name: contentItem.text
    }
    popup: Popup {
        y: box.height + 2
        width: box.width
        padding: 2
        implicitHeight: Math.min(contentItem.implicitHeight + 4, 360)
        contentItem: ListView { clip: true; implicitHeight: contentHeight; model: box.delegateModel; currentIndex: box.highlightedIndex; ScrollBar.vertical: Scroll { } }
        background: Rectangle { color: Theme.panel; border.color: Theme.strong; radius: Theme.round }
    }
}
