// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import orrastra

// Which way X, Y and Z go. Drag to turn the view, click an end to look from there.
Item {
    id: ball
    width: 84
    height: 84
    Accessible.role: Accessible.Graphic
    Accessible.name: "Axes of the view"
    readonly property var ends: {
        const a = App.axes, all = []
        for (let i = 0; i < 3 && a.length; i++)
            for (const s of [1, -1])
                all.push({ axis: i, back: s < 0, x: 42 + a[i * 3] * 30 * s, y: 42 - a[i * 3 + 1] * 30 * s, z: a[i * 3 + 2] * s })
        return all
    }
    Rectangle { anchors.fill: parent; radius: 42; color: "white"; opacity: hand.containsMouse ? 0.08 : 0 }
    Repeater {
        model: 6
        Item {
            id: end
            required property int index
            readonly property var at: ball.ends[index] ?? { axis: 0, x: 42, y: 42, z: 0, back: false }
            z: at.z
            Rectangle { // from the middle
                visible: !end.at.back
                readonly property real dx: end.at.x - 42
                readonly property real dy: end.at.y - 42
                x: 42; y: 41; height: 2; width: Math.hypot(dx, dy)
                transformOrigin: Item.Left
                rotation: Math.atan2(dy, dx) * 180 / Math.PI
                color: Theme.axes[end.at.axis]
                antialiasing: true
            }
            Rectangle {
                x: end.at.x - 9; y: end.at.y - 9; width: 18; height: 18; radius: 9
                color: end.at.back ? Qt.darker(Theme.axes[end.at.axis], 2.4) : Theme.axes[end.at.axis]
                Text { visible: !end.at.back; anchors.centerIn: parent; text: "XYZ"[end.at.axis]; color: "#101010"; font { pixelSize: 12; weight: Font.DemiBold } }
            }
        }
    }
    MouseArea {
        id: hand
        anchors.fill: parent
        hoverEnabled: true
        property point last
        property bool turned
        onPressed: mouse => { last = Qt.point(mouse.x, mouse.y); turned = false }
        onPositionChanged: mouse => {
            if (!pressed)
                return
            if (!turned && Math.hypot(mouse.x - last.x, mouse.y - last.y) < 3)
                return
            turned = true
            App.viewTurn((mouse.x - last.x) / 300, (mouse.y - last.y) / 300)
            last = Qt.point(mouse.x, mouse.y)
        }
        onReleased: mouse => {
            if (turned)
                return
            const near = ball.ends.filter(e => Math.hypot(e.x - mouse.x, e.y - mouse.y) < 11).sort((a, b) => b.z - a.z)[0]
            if (near)
                App.viewFrom(near.axis, near.back)
        }
    }
}
