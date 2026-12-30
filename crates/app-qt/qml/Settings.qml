// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Controls.Basic
import orrastra

// The settings of what was picked last: a box for each step it is made of.
ListView {
    id: page
    clip: true
    reuseItems: true
    boundsBehavior: Flickable.StopAtBounds
    interactive: false
    ScrollBar.vertical: Scroll { }
    WheelHandler { onWheel: e => page.contentY = Math.max(0, Math.min(page.contentHeight - page.height, page.contentY - e.angleDelta.y * 0.8)) }
    Accessible.role: Accessible.List
    Accessible.name: "Settings"

    // Goes on typing in the next number.
    function editNext(from, by) {
        for (let i = from + by; i >= 0 && i < count; i += by) {
            positionViewAtIndex(i, ListView.Contain)
            const line = itemAtIndex(i)
            if (line && line.what === "number") {
                line.edit()
                return
            }
        }
    }
    // For the trial: the first number there is.
    function firstNumber() {
        for (let i = 0; i < count; i++)
            if (itemAtIndex(i)?.what === "number")
                return itemAtIndex(i).numberField
        return null
    }

    // Where something is being typed, and whose value it is. A script can pick another object meanwhile: then the typing
    // ends, and what was typed goes where it was meant for.
    property Item typing
    function put(target, text, drag) {
        if (target.opened === App.opened) // not to another scene
            App.set(target.node, target.setting, target.part, text, drag)
    }

    model: LongList { id: rows; settings: true }
    Component.onCompleted: rows.renew()
    Connections { target: App; function onSettingsChangedAll() {
        const at = page.typing?.kept
        if (at && (at.opened !== App.opened || App.settingRow(at.node, at.setting, at.part) !== at.row))
            page.typing.stop()
        rows.renew()
    } }

    delegate: Item {
        id: line
        required property int index
        required property string label
        required property string said
        required property string what
        required property string node
        required property string setting
        required property int part
        required property string value
        required property real number
        required property real fill
        required property real step
        required property string help
        required property var choices
        required property bool on
        required property bool changed
        required property bool open
        required property real low
        required property real high
        required property bool last
        readonly property bool title: what === "title"
        readonly property var target: ({ node: node, setting: setting, part: part, row: index, opened: App.opened })
        readonly property Item numberField: control.item
        function edit() { control.item.edit() }
        width: page.width
        height: title ? 40 : last ? 36 : 31

        Rectangle { // the box behind
            x: 8
            y: line.title ? 6 : -4
            width: parent.width - 20
            height: line.title ? (line.open ? 38 : 32) : parent.height + 4
            color: Theme.card
            topLeftRadius: line.title ? Theme.round : 0
            topRightRadius: topLeftRadius
            bottomLeftRadius: line.last ? Theme.round : 0
            bottomRightRadius: bottomLeftRadius
        }
        Item {
            visible: line.title
            anchors { fill: parent; topMargin: 6; leftMargin: 8; rightMargin: 12 }
            activeFocusOnTab: line.title
            Accessible.role: Accessible.Button
            Accessible.name: line.label
            Accessible.description: line.open ? "open" : "closed"
            Accessible.onPressAction: App.turnBox(line.node)
            Keys.onSpacePressed: App.turnBox(line.node)
            Keys.onReturnPressed: App.turnBox(line.node)
            Rectangle { visible: parent.activeFocus; anchors.fill: parent; color: "transparent"; border.color: Theme.amber; radius: Theme.round }
            Icon { x: 6; anchors.verticalCenter: parent.verticalCenter; size: 14; source: "qrc:/icons/tria_" + (line.open ? "down" : "right") + ".svg"; color: Theme.dim }
            Text { x: 26; anchors.verticalCenter: parent.verticalCenter; text: line.title ? line.label : ""; color: Theme.value; font.weight: Font.DemiBold }
            Text { anchors { right: parent.right; rightMargin: 10; verticalCenter: parent.verticalCenter } text: line.title ? line.node : ""; color: Theme.faint; font.pixelSize: Theme.small; elide: Text.ElideMiddle; width: Math.min(implicitWidth, parent.width / 2) }
            TapHandler { enabled: line.title; onTapped: App.turnBox(line.node) }
        }
        Rectangle { visible: line.changed && !line.title; x: 12; y: 4; width: 2; height: 19; color: Theme.text } // not as it was made
        Text {
            id: named
            visible: !line.title
            anchors { left: parent.left; leftMargin: 20; right: control.left; rightMargin: 8; verticalCenter: control.verticalCenter }
            text: line.label
            color: Theme.dim
            elide: Text.ElideRight
            HoverHandler { id: over }
            TapHandler { acceptedButtons: Qt.RightButton; onTapped: back.popup() }
            Tip { visible: over.hovered && text; text: line.help }
        }
        Menu {
            id: back
            background: Rectangle { implicitWidth: 180; color: Theme.panel; border.color: Theme.strong; radius: Theme.round }
            MenuItem {
                id: reset
                text: "Reset to Default"
                enabled: line.changed
                contentItem: Text { text: reset.text; color: reset.enabled ? Theme.text : Theme.off }
                background: Rectangle { color: reset.highlighted ? Theme.row : "transparent" }
                onTriggered: App.reset(line.node, line.setting)
            }
        }
        Loader {
            id: control
            visible: !line.title
            anchors { right: parent.right; rightMargin: 22 }
            width: Math.round((parent.width - 50) * 0.56)
            height: 26
            sourceComponent: ({ number: aNumber, choice: aChoice, "switch": aSwitch, text: aText })[line.what] ?? null
        }
        Component {
            id: aNumber
            NumberField {
                id: numeral
                target: line.target
                onEditingChanged: if (editing) page.typing = numeral; else if (page.typing === numeral) page.typing = null
                name: line.said
                shown: line.value
                value: line.number
                stepSize: line.step
                fill: line.fill
                minimumValue: line.low
                maximumValue: line.high
                onWanted: (target, text, drag) => page.put(target, text, drag)
                onNext: by => page.editNext(line.index, by)
            }
        }
        Component {
            id: aChoice
            Choice {
                Accessible.name: line.said
                model: line.choices
                currentIndex: (line.choices ?? []).indexOf(line.value)
                onActivated: i => { App.set(line.node, line.setting, -1, line.choices[i], 0); currentIndex = Qt.binding(() => (line.choices ?? []).indexOf(line.value)) }
            }
        }
        Component {
            id: aSwitch
            Item { Tick { on: line.on; Accessible.name: line.said; onToggled: App.set(line.node, line.setting, -1, line.on ? "false" : "true", 0) } }
        }
        Component {
            id: aText
            Entry {
                Accessible.name: line.said
                id: words
                property var kept
                property string was
                function put() {
                    if (kept && text !== was)
                        page.put(kept, text, 0)
                    was = text
                }
                function stop() {
                    put()
                    kept = null
                    if (page.typing === words)
                        page.typing = null
                    text = Qt.binding(() => line.value)
                }
                text: line.value
                onActiveFocusChanged: {
                    if (!activeFocus)
                        return stop()
                    kept = line.target
                    text = was = text // from here on it is the person's
                    page.typing = words
                }
                onAccepted: put()
                Keys.onEscapePressed: { text = was; root.rest() }
            }
        }
    }
    footer: Item { height: 12 }
}
