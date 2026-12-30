// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Controls.Basic
import orrastra

ToolTip {
    id: tip
    property string key
    delay: 600
    padding: 8
    contentItem: Row {
        spacing: 12
        Text { text: tip.text; color: Theme.text; width: Math.min(implicitWidth, 320); wrapMode: Text.Wrap }
        Text { text: tip.key; color: Theme.faint; visible: text }
    }
    background: Rectangle { color: Theme.base; border.color: Theme.strong; radius: Theme.round }
}
