// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Shapes
import orrastra

// A wire on its way to a plug.
Shape {
    id: wire
    property point from
    property point to
    property real way: 1
    property real scale1: 1
    readonly property real bend: Math.max(Math.abs(to.x - from.x) / 2, 30 * scale1) * way
    preferredRendererType: Shape.CurveRenderer
    ShapePath {
        strokeColor: Theme.amber
        strokeWidth: 2
        fillColor: "transparent"
        startX: wire.from.x
        startY: wire.from.y
        PathCubic { x: wire.to.x; y: wire.to.y; control1X: wire.from.x + wire.bend; control1Y: wire.from.y; control2X: wire.to.x - wire.bend; control2Y: wire.to.y }
    }
}
