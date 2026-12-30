// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Controls.Basic
import orrastra

// A line one can type in.
TextField {
    id: entry
    implicitHeight: 28
    leftPadding: 8
    rightPadding: 8
    topPadding: 0
    bottomPadding: 0
    verticalAlignment: Text.AlignVCenter
    color: Theme.value
    placeholderTextColor: Theme.faint
    selectionColor: Theme.amber
    selectedTextColor: "#101010"
    selectByMouse: true
    background: Rectangle { color: Theme.field; radius: Theme.round; border.color: entry.activeFocus ? Theme.amber : Theme.line }
}
