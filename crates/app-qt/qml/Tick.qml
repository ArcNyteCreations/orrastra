// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import orrastra

Rectangle {
    id: tick
    property bool on
    signal toggled
    width: 18
    height: 18
    y: 4
    radius: 3
    color: on ? Theme.amber : Theme.field
    border.color: activeFocus ? Theme.value : on ? Theme.amber : Theme.off
    activeFocusOnTab: true
    Accessible.role: Accessible.CheckBox
    Accessible.checkable: true
    Accessible.checked: on
    Accessible.onToggleAction: toggled()
    Accessible.onPressAction: toggled()
    Keys.onSpacePressed: toggled()
    Text { anchors.centerIn: parent; visible: tick.on; text: "✓"; color: "#101010"; font { pixelSize: 14; weight: Font.Bold } }
    TapHandler { onTapped: { tick.forceActiveFocus(); tick.toggled() } }
}
