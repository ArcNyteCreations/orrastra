// SPDX-License-Identifier: GPL-3.0-or-later
pragma Singleton
import QtQuick
import orrastra

QtObject {
    readonly property var all: JSON.parse(App.commands())
    readonly property var byId: all.reduce((to, c) => { to[c.id] = c; return to }, {})
    // whether a tool that switches something is on
    function on(id: string): bool {
        switch (id) {
        case "toggle_sidebar": return App.sidebar
        case "toggle_tools": return App.tools
        case "toggle_nodes": return App.panel === 1
        case "toggle_python": return App.panel === 2
        case "toggle_meter": return App.meter
        case "toggle_grid": return App.grid
        case "shade_solid": return !App.colors
        case "shade_color": return App.colors
        case "view_flat": return !App.flat
        case "go_layout": return App.workspace === 0
        case "go_modeling": return App.workspace === 1
        case "go_shading": return App.workspace === 2
        }
        return false
    }
}
