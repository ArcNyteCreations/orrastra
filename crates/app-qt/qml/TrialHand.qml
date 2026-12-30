// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import orrastra

// The hand of the speed trial (Trial in core): real mouse and key events, made before each picture.
Item {
    id: hand
    required property Window window
    required property Item view
    required property Item canvas
    required property Item settings
    property int part: -1
    property var held // the button that is down
    property point at
    property int typed
    property bool asked
    property int pictures
    Connections {
        target: App
        function onTrialChanged() { window.update() }
    }
    Connections {
        target: window
        enabled: App.trial
        function onAfterAnimating() { hand.step() } // once for each picture
    }

    function middle(item) { return item.mapToItem(null, item.width / 2, item.height / 2) }
    function down(point, button) { move(point); App.handMouse(point.x, point.y, button, true, false); held = button; at = point }
    function up() { if (held) App.handMouse(at.x, at.y, held, false, false); held = undefined }
    function move(point) { at = point; App.handMouse(point.x, point.y, held ?? 0, !!held, true) }
    function hold(point, button) { if (held) move(point); else down(point, button) }
    function circle(item, t) {
        const m = middle(item), a = t * Math.PI * 6
        hold(Qt.point(m.x + Math.cos(a) * item.width * 0.3, m.y + Math.sin(a) * item.height * 0.3), Qt.MiddleButton)
    }
    function step() {
        if (++pictures < 5) // the window has just opened
            return Qt.callLater(window.update)
        const now = App.trialNow()
        if (!now.length) {
            up()
            part = -1
            pictures = 0
            return
        }
        Qt.callLater(window.update)
        const [what, t] = now
        if (what !== part) {
            up()
            root.rest()
            part = what
            typed = 0
            asked = false
            if ((what === 1) !== (App.panel === 1))
                App.run("toggle_nodes")
            if (what === 0 || what === 4)
                App.runSurely("open_practice")
            else if (what === 1)
                App.nodesFrame()
            else if (what === 2)
                App.run("frame_all")
            else if (what === 3)
                App.pickRow(0, 0)
            else if (what === 5)
                App.runWith("run_script", JSON.stringify({ code: "while True: pass" }))
            else
                App.run("stop_script")
            return // the window shows what is new before a hand reaches for it
        }
        const field = what === 3 || what === 4 ? settings.firstNumber() : null
        switch (what) {
        case 0:
        case 2:
        case 5:
            circle(view, t)
            break
        case 1:
            circle(canvas, t)
            break
        case 3:
            if (field || held) {
                const m = middle(field ?? settings)
                hold(Qt.point(m.x + Math.sin(t * 8 * Math.PI) * 60, held ? at.y : m.y), Qt.LeftButton)
            }
            break
        case 4:
            if (field && !asked) {
                hold(middle(field), Qt.LeftButton)
                up()
                asked = true
            }
            if (typed < Math.floor(t * 40)) {
                typed += 1
                App.handTypes(String(typed % 9 + 1))
            }
        }
    }
}
