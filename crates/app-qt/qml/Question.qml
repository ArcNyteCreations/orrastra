// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Controls.Basic
import orrastra

// Every dialog of ours: a title, what is asked, and answers.
Popup {
    id: question
    property string title
    property string text
    property var answers: [] // the first is the one Enter gives
    property bool ready: true
    default property alias inside: body.data
    signal answered(int which)
    parent: Overlay.overlay
    anchors.centerIn: parent
    width: 420
    modal: true
    focus: true
    padding: 18
    closePolicy: Popup.CloseOnEscape
    onClosed: root.rest()
    function give(which) { close(); answered(which) }
    background: Rectangle { color: Theme.panel; border.color: Theme.strong; radius: 6 }
    Overlay.modal: Rectangle { color: "#80000000" }
    contentItem: Column {
        spacing: 12
        focus: true
        Keys.onReturnPressed: if (question.ready) question.give(0)
        Keys.onEnterPressed: if (question.ready) question.give(0)
        Accessible.role: Accessible.Dialog
        Accessible.name: question.title
        Text { text: question.title; color: Theme.value; font { pixelSize: Theme.large; weight: Font.DemiBold } }
        Text { visible: text; text: question.text; color: Theme.dim; width: parent.width; wrapMode: Text.Wrap }
        Column { id: body; width: parent.width; spacing: 8 }
        Row {
            anchors.right: parent.right
            spacing: 8
            layoutDirection: Qt.RightToLeft
            Repeater {
                model: question.answers
                Press {
                    required property string modelData
                    required property int index
                    text: modelData
                    plain: false
                    lit: index === 0
                    enabled: index > 0 || question.ready
                    onClicked: question.give(index)
                    Keys.onReturnPressed: clicked() // the one Tab went to, not the first
                    Keys.onEnterPressed: clicked()
                }
            }
        }
    }
}
