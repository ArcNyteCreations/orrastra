// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import orrastra

// The edge between two parts of the window. `moved` tells how far the hand is, from where it began.
Item {
    id: edge
    property bool upright: true
    signal began
    signal moved(real by)
    implicitWidth: 6
    implicitHeight: 6
    Rectangle {
        anchors.centerIn: parent
        width: edge.upright ? 3 : 36
        height: edge.upright ? 36 : 3
        radius: 1.5
        color: hand.containsMouse || hand.pressed ? Theme.amber : Theme.strong
    }
    MouseArea {
        id: hand
        anchors { fill: parent; margins: -2 }
        hoverEnabled: true
        cursorShape: edge.upright ? Qt.SplitHCursor : Qt.SplitVCursor
        property real from
        function at(mouse) { const p = mapToItem(null, mouse.x, mouse.y); return edge.upright ? p.x : p.y }
        onPressed: mouse => { from = at(mouse); edge.began() }
        onPositionChanged: mouse => { if (pressed) edge.moved(at(mouse) - from) }
    }
}
