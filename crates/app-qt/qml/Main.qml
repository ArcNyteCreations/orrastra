// SPDX-License-Identifier: GPL-3.0-or-later
import QtCore
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Dialogs
import orrastra

ApplicationWindow {
    id: window
    width: 1440
    height: 860
    minimumWidth: 720
    minimumHeight: 480
    title: (App.changed ? "● " : "") + App.name + " - Orrastra"
    color: Theme.base
    font.pixelSize: Theme.normal

    property real sideWidth: 350
    property real panelPart: 0.42
    property var waiting // to be done when all that was asked for is there
    property var afterSave
    property bool leaving

    FocusScope {
        id: root
        anchors { fill: parent; margins: 4 }
        focus: true
        function rest() { idle.forceActiveFocus() }
        Item { id: idle; focus: true }
        // Keys that no field took are for the tools.
        Keys.onPressed: e => e.accepted = App.key(e.key, e.modifiers, view.over ? 1 : nodes.over ? 2 : 0)

        TopBar { id: top; anchors { left: parent.left; right: side.visible ? edge.left : parent.right } }
        ViewArea {
            id: view
            anchors { left: parent.left; right: top.right; top: top.bottom; topMargin: 4; bottom: App.panel ? panelEdge.top : bottom.top; bottomMargin: App.panel ? 0 : 4 }
        }
        Splitter {
            id: panelEdge
            visible: App.panel > 0
            upright: false
            anchors { left: parent.left; right: top.right; bottom: panel.top }
            property real was
            onBegan: was = panel.height
            onMoved: by => window.panelPart = Math.max(0.15, Math.min(0.8, (was - by) / root.height))
        }
        Rectangle {
            id: panel
            visible: App.panel > 0
            anchors { left: parent.left; right: top.right; bottom: bottom.top; bottomMargin: 4 }
            height: Math.round(root.height * window.panelPart)
            color: Theme.panel
            radius: 6
            NodePanel { id: nodes; anchors.fill: parent; visible: App.panel === 1 }
            PythonPanel { anchors.fill: parent; visible: App.panel === 2 }
        }
        BottomBar { id: bottom; anchors { left: parent.left; right: top.right; bottom: parent.bottom } }
        Splitter {
            id: edge
            visible: App.sidebar
            anchors { right: side.left; top: parent.top; bottom: parent.bottom }
            property real was
            onBegan: was = side.width
            onMoved: by => window.sideWidth = Math.max(240, was - by)
        }
        Sidebar { id: side; visible: App.sidebar; width: Math.min(window.sideWidth, root.width * 0.45); anchors { right: parent.right; top: parent.top; bottom: parent.bottom } }
    }

    Search { }
    AskForm { id: form }
    FileDialog {
        id: file
        property string command
        nameFilters: ["Orrastra scenes (*.orrun)", "All files (*)"]
        defaultSuffix: "orrun"
        currentFolder: StandardPaths.writableLocation(StandardPaths.DocumentsLocation)
        onAccepted: {
            // "file:///C:/x" is C:/x, "file:///x" is /x, "file://server/x" is //server/x
            const path = decodeURIComponent(String(selectedFile)).replace(/^file:\/\/\/(?=[A-Za-z]:)/, "").replace(/^file:\/\/(?=\/)/, "").replace(/^file:/, "")
            App.runWith(command, JSON.stringify({ path: path }))
        }
        onRejected: window.afterSave = null
    }
    Question {
        id: sure
        property var then
        title: "Save " + App.name + "?"
        text: "It has changes that are not saved. They are lost otherwise."
        answers: ["Save", "Don't Save", "Cancel"]
        onAnswered: which => {
            if (which === 0) {
                window.afterSave = then
                App.run("save")
            } else if (which === 1) {
                then()
            }
        }
    }
    // Does `then` when nothing can get lost by it, and asks before that when something could.
    function whenSaved(then) {
        root.rest() // what is being typed counts
        waiting = then
        goOn()
    }
    function goOn() {
        if (!waiting || App.behind())
            return
        const then = waiting
        waiting = null
        if (!App.changed)
            then()
        else if (!sure.opened) {
            sure.then = then
            sure.open()
        }
    }
    Timer { interval: 10; repeat: true; running: !!window.waiting; onTriggered: window.goOn() }
    TrialHand { window: window; view: view; canvas: nodes.canvas; settings: side.settings }

    Connections {
        target: App
        function onAskFor(id) {
            const command = Commands.byId[id]
            if (command.inputs[0].id !== "path") {
                form.ask(command)
                return
            }
            file.command = id
            file.fileMode = id === "load_scene" ? FileDialog.OpenFile : FileDialog.SaveFile
            if (id === "save_scene")
                file.selectedFile = file.currentFolder + "/" + App.name + ".orrun"
            file.open()
        }
        function onQuitChanged() {
            if (App.quit) {
                window.leaving = App.trial
                Qt.callLater(window.close) // not in the middle of a picture
            }
        }
        function onChangedChanged() {
            const then = window.afterSave
            if (then && !App.changed) {
                window.afterSave = null
                then()
            }
        }
        function onNoticeNumberChanged() { if (App.noticeBad) window.afterSave = null }
        function onFinishTyping() { root.rest() }
        function onLosing(id) { window.whenSaved(() => App.runSurely(id)) }
    }
    function leave() { leaving = true; close() }
    onClosing: close => {
        close.accepted = leaving || App.trial
        if (!close.accepted)
            whenSaved(leave)
    }
}
