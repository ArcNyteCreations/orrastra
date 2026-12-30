// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import orrastra

// A number: drag it (Shift: finer, Ctrl: in round steps), or click and type.
Rectangle {
    id: field
    property string shown
    property real value
    property real stepSize: 0.01
    property real minimumValue
    property real maximumValue
    property real fill: -1
    property bool editing
    property string name
    property var target // whose number it is now; while a hand is at it, it stays the one of the beginning
    property var kept
    signal wanted(var target, string text, int drag)
    signal next(int by)
    property int number
    property bool pulling
    property real start
    property real from
    property bool pulled

    function edit() { kept = target; editing = true }
    function step(by) { wanted(target, String(value + by * stepSize), 0) }
    function stop() { typing.item?.finish(true) }

    implicitHeight: 26
    color: hand.containsMouse && !editing ? "#292929" : Theme.field
    radius: Theme.round
    border.color: activeFocus ? Theme.amber : Theme.line
    activeFocusOnTab: true
    clip: true
    Accessible.role: Accessible.SpinBox
    Accessible.name: name
    Accessible.description: shown
    Accessible.onIncreaseAction: step(1)
    Accessible.onDecreaseAction: step(-1)
    Keys.onReturnPressed: edit()
    Keys.onEnterPressed: edit()
    Keys.onLeftPressed: step(-1)
    Keys.onRightPressed: step(1)

    Rectangle { // how far it is in its usual range
        visible: field.fill >= 0 && !field.editing
        x: 1; y: 1; height: parent.height - 2
        width: Math.max(0, (parent.width - 2) * field.fill)
        radius: Theme.round - 1
        color: Theme.amberTint
    }
    Text {
        visible: !field.editing
        anchors { fill: parent; rightMargin: 8; leftMargin: 8 }
        verticalAlignment: Text.AlignVCenter
        horizontalAlignment: Text.AlignRight
        elide: Text.ElideLeft
        text: field.shown
        color: Theme.value
        font.features: { "tnum": 1 }
    }
    MouseArea {
        id: hand
        anchors.fill: parent
        enabled: !field.editing
        hoverEnabled: true
        preventStealing: true
        cursorShape: Qt.SizeHorCursor
        onPressed: mouse => {
            field.forceActiveFocus()
            field.kept = field.target
            field.start = field.value
            field.from = mouse.x
            field.pulled = false
            field.pulling = true
        }
        onPositionChanged: mouse => {
            if (!pressed || !field.pulled && Math.abs(mouse.x - field.from) < 4)
                return
            if (!field.pulled) {
                field.pulled = true
                field.number = App.newDrag()
                field.from = mouse.x
            }
            const fine = mouse.modifiers & Qt.ShiftModifier ? 0.1 : 1
            let to = field.start + (mouse.x - field.from) * field.stepSize * fine
            if (mouse.modifiers & Qt.ControlModifier)
                to = Math.round(to / (field.stepSize * 10)) * field.stepSize * 10
            to = Math.max(field.minimumValue, Math.min(field.maximumValue, to))
            field.wanted(field.kept, to.toFixed(6), field.number)
        }
        onReleased: { field.pulling = false; if (!field.pulled) field.edit() }
        onCanceled: field.pulling = false
    }
    Loader {
        id: typing
        anchors.fill: parent
        active: field.editing
        sourceComponent: Entry {
            property bool done
            property string was
            function finish(keep) {
                if (done)
                    return
                done = true
                if (keep && text !== was)
                    field.wanted(field.kept, text, 0)
                field.editing = false
            }
            horizontalAlignment: Text.AlignRight
            Accessible.name: field.name
            Component.onCompleted: { text = was = field.shown; forceActiveFocus(); selectAll() }
            onAccepted: { finish(true); field.forceActiveFocus() }
            Keys.onEscapePressed: { finish(false); field.forceActiveFocus() }
            Keys.onTabPressed: { finish(true); field.next(1) }
            Keys.onBacktabPressed: { finish(true); field.next(-1) }
            onActiveFocusChanged: if (!activeFocus) finish(true)
        }
    }
}
