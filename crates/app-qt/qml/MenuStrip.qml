// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Controls.Basic
import orrastra

MenuBar {
    id: bar
    property bool overView
    spacing: 0
    padding: 0
    background: null
    delegate: MenuBarItem {
        id: title
        implicitHeight: Theme.line1
        leftPadding: 10
        rightPadding: 10
        contentItem: Text {
            text: title.text
            color: Theme.text
            verticalAlignment: Text.AlignVCenter
            style: bar.overView ? Text.Raised : Text.Normal
            styleColor: "#a0000000"
        }
        background: Rectangle { radius: Theme.round; color: title.highlighted || title.hovered ? Theme.hover : "transparent" }
    }
}
