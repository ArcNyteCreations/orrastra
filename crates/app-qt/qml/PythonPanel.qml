// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import orrastra

Item {
    id: panel
    function start() { App.runWith("run_script", JSON.stringify({ code: code.text })) }

    RowLayout {
        id: head
        anchors { left: parent.left; right: parent.right; leftMargin: 14; rightMargin: 8 }
        height: 40
        spacing: 6
        Icon { source: "qrc:/icons/console.svg" }
        Text { text: "Python"; color: Theme.value; font { pixelSize: Theme.large; weight: Font.DemiBold } }
        Text { text: App.running ? "running" : ""; color: Theme.live; Layout.leftMargin: 6 }
        Item { Layout.fillWidth: true }
        Press { text: "Run"; picture: "play"; plain: false; implicitHeight: 28; enabled: !App.running; help: "Run the script"; key: "Ctrl+Enter"; onClicked: panel.start() }
        Press { text: "Stop"; picture: "cancel"; plain: false; implicitHeight: 28; enabled: App.running; help: "Stop the script, whatever it is doing"; key: "Ctrl+."; onClicked: App.run("stop_script") }
        Press { picture: "x"; size: 14; help: "Close"; onClicked: App.run("toggle_python") }
    }
    component Page: Flickable {
        id: page
        property alias area: area
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        ScrollBar.vertical: Scroll { }
        ScrollBar.horizontal: Scroll { }
        TextArea.flickable: TextArea {
            id: area
            font { family: "JetBrains Mono"; pixelSize: Theme.normal }
            color: Theme.text
            placeholderTextColor: Theme.faint
            selectionColor: Theme.amber
            selectedTextColor: "#101010"
            selectByMouse: true
            tabStopDistance: 32
            background: Rectangle { color: Theme.field; radius: Theme.round; border.color: area.activeFocus ? Theme.amber : Theme.line }
        }
    }
    RowLayout {
        anchors { left: parent.left; right: parent.right; top: head.bottom; bottom: parent.bottom; margins: 6; topMargin: 0 }
        spacing: 6
        Page {
            Layout.fillWidth: true
            Layout.fillHeight: true
            area {
                id: code
                placeholderText: "for i in range(5):\n    app.run(\"add_cube\")"
                Accessible.name: "Script"
                Keys.onPressed: e => {
                    if (e.modifiers & Qt.ControlModifier && (e.key === Qt.Key_Return || e.key === Qt.Key_Enter)) {
                        panel.start()
                        e.accepted = true
                    } else if (e.key === Qt.Key_Tab && !e.modifiers) {
                        code.insert(code.cursorPosition, "    ")
                        e.accepted = true
                    }
                }
            }
        }
        Page {
            id: output
            Layout.fillWidth: true
            Layout.fillHeight: true
            area {
                readOnly: true
                text: App.log
                textFormat: TextEdit.PlainText
                placeholderText: "What scripts print shows here"
                Accessible.name: "What scripts printed"
                onTextChanged: Qt.callLater(() => output.contentY = Math.max(0, output.contentHeight - output.height))
            }
        }
    }
}
