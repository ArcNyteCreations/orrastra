// SPDX-License-Identifier: GPL-3.0-or-later
pragma Singleton
import QtQuick
import orrastra

// The old app's colors and sizes: quiet grays, amber for what is on, cyan only for what is live.
QtObject {
    readonly property color base: "#1c1c1c"
    readonly property color header: "#2e2e2e"
    readonly property color panel: "#2b2b2b"
    readonly property color card: "#373737"
    readonly property color cardEdge: "#444444"
    readonly property color field: "#212121"
    readonly property color button: "#4c4c4c"
    readonly property color buttonHover: "#5a5a5a"
    readonly property color hover: "#434343"
    readonly property color strong: "#5c5c5c"
    readonly property color line: "#4f4f4f"
    readonly property color canvas: "#212121"
    readonly property color amber: "#ff9f2e"
    readonly property color amberFill: "#4a3b28"
    readonly property color amberTint: Qt.rgba(1, 0.624, 0.18, 0.3)
    readonly property color row: "#4d4d4d"
    readonly property color text: "#e4e4e4"
    readonly property color dim: "#c4c4c4"
    readonly property color faint: "#ababab"
    readonly property color off: "#7d7d7d"
    readonly property color value: "#f2f2f2"
    readonly property color live: "#38e0ff"
    readonly property color error: "#ff8f8f"
    readonly property color saved: "#41e29a"
    readonly property color shape: "#ffb765"
    readonly property color lamp: "#ffd08a"
    readonly property var axes: ["#ff8296", "#9be22d", "#5aa9ff"]

    readonly property int round: 4
    readonly property int line1: 32 // the height of a row and of what is clicked
    readonly property int bar: 48
    readonly property int small: 12
    readonly property int normal: 13
    readonly property int large: 15

    // what the list of tools calls its icons
    readonly property var icons: ({
        cut: "select_subtract", join: "select_extend", cube: "mesh_cube", cylinder: "mesh_cylinder", sphere: "mesh_uvsphere",
        cone: "mesh_cone", torus: "mesh_torus", capsule: "mesh_capsule"
    })
}
