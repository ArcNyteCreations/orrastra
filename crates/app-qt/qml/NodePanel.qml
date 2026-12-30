// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Layouts
import orrastra.items
import orrastra

Item {
    id: panel
    readonly property bool over: hand.containsMouse
    readonly property alias canvas: canvas
    property var wanted // a box to show, once there is room

    RowLayout {
        id: head
        anchors { left: parent.left; right: parent.right; leftMargin: 14; rightMargin: 8 }
        height: 40
        spacing: 6
        Icon { source: "qrc:/icons/nodetree.svg" }
        Text { text: "Node Editor"; color: Theme.value; font { pixelSize: Theme.large; weight: Font.DemiBold } }
        MenuStrip { ToolMenu { title: "Node" } }
        Item { Layout.fillWidth: true }
        Text { text: App.nodes.toLocaleString(Qt.locale("en"), "f", 0) + (App.nodes === 1 ? " node" : " nodes") + "  ·  " + Math.round(graph.zoom * 100) + "%"; color: Theme.dim }
        Press { text: "Add"; plain: false; implicitHeight: 28; onClicked: { App.nodesMiddle(graph.fromX + graph.width / 2 / graph.zoom, graph.fromY + graph.height / 2 / graph.zoom); App.run("search") } }
        Press { text: "Frame All"; plain: false; implicitHeight: 28; key: "Home"; onClicked: App.nodesFrame() }
        Press { picture: "x"; size: 14; help: "Close"; onClicked: App.run("toggle_nodes") }
    }
    Rectangle {
        id: canvas
        anchors { left: parent.left; right: parent.right; top: head.bottom; bottom: parent.bottom; margins: 6; topMargin: 0 }
        color: Theme.canvas
        radius: Theme.round
        clip: true
        onWidthChanged: panel.show()
        onHeightChanged: panel.show()

        NodeGraph {
            id: graph
            anchors.fill: parent
            zoom: 1
            fromX: -40
            fromY: -40
            Accessible.role: Accessible.Graphic
            Accessible.name: "Nodes, " + App.nodes
            function follow() { App.nodesMiddle(fromX + width / 2 / zoom, fromY + height / 2 / zoom) }
        }
        Connections {
            target: App
            function onGraphChanged() { graph.update() }
            function onFrameNodes(left, top, width, height) { panel.wanted = [left, top, width, height]; panel.show() }
        }
        MouseArea {
            id: hand
            anchors.fill: parent
            hoverEnabled: true
            acceptedButtons: Qt.LeftButton | Qt.MiddleButton | Qt.RightButton
            property point from
            property point last
            property int what // 0 nothing, 1 cards, 2 a wire, 3 the canvas, 4 a box
            function gx(x) { return graph.fromX + x / graph.zoom }
            function gy(y) { return graph.fromY + y / graph.zoom }
            onPressed: mouse => {
                root.rest()
                from = last = Qt.point(mouse.x, mouse.y)
                if (mouse.button === Qt.LeftButton) {
                    what = App.nodesPress(gx(mouse.x), gy(mouse.y), 9 / Math.min(1, graph.zoom), mouse.modifiers) || 4
                    if (what === 2)
                        wire.start = App.nodesWire()
                    if (what === 4 && !(mouse.modifiers & Qt.ShiftModifier))
                        App.run("select_none")
                } else {
                    what = 3
                }
            }
            onPositionChanged: mouse => {
                if (pressed && what === 3) {
                    graph.fromX -= (mouse.x - last.x) / graph.zoom
                    graph.fromY -= (mouse.y - last.y) / graph.zoom
                } else if (pressed && what === 1 && Math.hypot(mouse.x - from.x, mouse.y - from.y) > 3) {
                    from = Qt.point(-1e9, 0) // it moves from here on
                    App.nodesDrag(gx(mouse.x), gy(mouse.y))
                }
                last = Qt.point(mouse.x, mouse.y)
            }
            onReleased: mouse => {
                if (what === 4 && (band.width > 3 || band.height > 3))
                    App.nodesBox(gx(band.x), gy(band.y), band.width / graph.zoom, band.height / graph.zoom, mouse.modifiers)
                App.nodesRelease(gx(mouse.x), gy(mouse.y), 9 / Math.min(1, graph.zoom), mouse.modifiers)
                what = 0
                graph.follow()
            }
            onWheel: wheel => {
                const to = Math.max(0.01, Math.min(3, graph.zoom * Math.pow(1.2, wheel.angleDelta.y / 120)))
                const x = gx(wheel.x), y = gy(wheel.y)
                graph.zoom = to
                graph.fromX = x - wheel.x / to
                graph.fromY = y - wheel.y / to
                graph.follow()
            }
            Band { id: band; visible: hand.pressed && hand.what === 4; from: hand.from; to: hand.last }
            Wire {
                id: wire
                property var start: []
                visible: hand.pressed && hand.what === 2 && start.length > 0
                way: start[2] ?? 1
                from: Qt.point(((start[0] ?? 0) - graph.fromX) * graph.zoom, ((start[1] ?? 0) - graph.fromY) * graph.zoom)
                to: hand.last
                scale1: graph.zoom
            }
        }
        Text {
            visible: App.nodes === 0
            anchors.centerIn: parent
            text: "No nodes yet. Add a shape, or press Add."
            color: Theme.faint
        }
    }
    property bool seen
    onVisibleChanged: if (visible && !seen) { seen = true; App.nodesFrame() }
    function show() {
        if (canvas.width < 50 || canvas.height < 50)
            return
        if (!wanted) {
            graph.follow()
            return
        }
        const [x, y, w, h] = wanted
        const zoom = Math.max(0.01, Math.min(1, (canvas.width - 40) / w, (canvas.height - 40) / h))
        graph.zoom = zoom
        graph.fromX = x + w / 2 - canvas.width / 2 / zoom
        graph.fromY = y + h / 2 - canvas.height / 2 / zoom
        graph.follow()
        wanted = undefined
    }
}
