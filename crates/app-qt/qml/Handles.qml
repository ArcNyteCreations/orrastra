// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Shapes
import orrastra

// What the Move and Rotate tools are held by.
Item {
    id: handles
    readonly property var at: App.handles
    visible: at.length > 0
    function end(i) { return Qt.point(at[2 + i * 2] ?? 0, at[3 + i * 2] ?? 0) }

    Repeater {
        model: App.tool === 1 ? 3 : 0
        Item {
            id: arrow
            required property int index
            readonly property point to: handles.end(index)
            readonly property real cx: handles.at[0] ?? 0
            readonly property real cy: handles.at[1] ?? 0
            readonly property real length: Math.hypot(to.x - cx, to.y - cy)
            visible: length > 12
            x: cx
            y: cy
            rotation: Math.atan2(to.y - cy, to.x - cx) * 180 / Math.PI
            transformOrigin: Item.TopLeft
            Rectangle { x: 12; y: -1.25; width: Math.max(0, arrow.length - 12); height: 2.5; color: Theme.axes[arrow.index]; antialiasing: true }
            Rectangle { x: arrow.length - 5; y: -5; width: 10; height: 10; color: Theme.axes[arrow.index]; antialiasing: true }
        }
    }
    Rectangle { visible: App.tool === 1; x: (handles.at[0] ?? 0) - 6; y: (handles.at[1] ?? 0) - 6; width: 12; height: 12; color: "#f2f2f2" }

    Repeater {
        model: App.tool === 2 ? 3 : 0
        Shape {
            id: ring
            required property int index
            anchors.fill: parent
            preferredRendererType: Shape.CurveRenderer
            ShapePath {
                strokeColor: Theme.axes[ring.index]
                strokeWidth: 2.5
                fillColor: "transparent"
                PathPolyline {
                    path: {
                        const c = Qt.point(handles.at[0] ?? 0, handles.at[1] ?? 0)
                        const a = handles.end((ring.index + 1) % 3), b = handles.end((ring.index + 2) % 3), all = []
                        for (let i = 0; i <= 64; i++) {
                            const s = Math.sin(i * Math.PI / 32), k = Math.cos(i * Math.PI / 32)
                            all.push(Qt.point(c.x + (a.x - c.x) * k + (b.x - c.x) * s, c.y + (a.y - c.y) * k + (b.y - c.y) * s))
                        }
                        return all
                    }
                }
            }
        }
    }
}
