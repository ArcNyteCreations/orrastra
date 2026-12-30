// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import orrastra

// The box one picks with.
Rectangle {
    property point from
    property point to
    x: Math.min(from.x, to.x)
    y: Math.min(from.y, to.y)
    width: Math.abs(from.x - to.x)
    height: Math.abs(from.y - to.y)
    color: Qt.rgba(1, 0.624, 0.18, 0.1)
    border.color: Theme.amber
}
