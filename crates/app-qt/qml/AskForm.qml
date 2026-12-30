// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import orrastra

// Asks for what a tool has to know, made from its inputs.
Question {
    id: form
    property var command: ({ name: "", help: "", inputs: [] })
    property var given: ({})
    title: command.name.replace("...", "")
    text: command.help
    answers: [title, "Cancel"]
    function ask(what) {
        command = what
        // what gets the name is what is picked now: a script can pick something else while this is open
        given = what.id === "rename" ? { nodes: App.pickedNode() } : {}
        open()
        Qt.callLater(() => fields.itemAt(0)?.start())
    }
    onAnswered: which => { if (which === 0) App.runWith(command.id, JSON.stringify(given)) }
    Repeater {
        id: fields
        model: form.command.inputs.filter(i => !form.given.nodes || i.id !== "nodes")
        Column {
            id: input
            required property var modelData
            width: parent.width
            spacing: 4
            function start() { if (entry.visible) { entry.forceActiveFocus(); entry.selectAll() } }
            Component.onCompleted: entry.text = modelData.id === "label" ? App.picked : modelData.default
            Text { text: input.modelData.name; color: Theme.dim }
            Entry {
                id: entry
                visible: input.modelData.kind !== "choice"
                width: parent.width
                placeholderText: input.modelData.help
                Accessible.name: input.modelData.name
                onTextChanged: form.given[input.modelData.id] = text
                onAccepted: form.give(0)
            }
            Choice {
                visible: input.modelData.kind === "choice"
                width: parent.width
                model: input.modelData.choices
                Accessible.name: input.modelData.name
                currentIndex: Math.max(0, input.modelData.choices.indexOf(input.modelData.default))
                onActivated: form.given[input.modelData.id] = currentText
            }
        }
    }
}
