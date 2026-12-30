// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import orrastra

// What Orrastra has to tell. Goes away by itself.
Rectangle {
    id: notice
    property bool on
    opacity: on ? 1 : 0
    visible: opacity > 0
    color: "#f0262626"
    border.color: App.noticeBad ? Theme.error : Theme.strong
    radius: Theme.round
    width: said.width + 32
    height: said.height + 18
    Behavior on opacity { NumberAnimation { duration: 120 } }
    Text {
        id: said
        anchors.centerIn: parent
        width: Math.min(implicitWidth, notice.parent.width - 80)
        wrapMode: Text.Wrap
        text: App.notice
        color: App.noticeBad ? Theme.error : Theme.text
        Accessible.role: Accessible.AlertMessage
        Accessible.name: text
    }
    Timer { id: gone; interval: App.noticeBad ? 8000 : 3000; onTriggered: notice.on = false }
    Connections {
        target: App
        function onNoticeNumberChanged() {
            notice.on = true
            gone.restart()
            said.Accessible.announce(App.notice, App.noticeBad ? Accessible.Assertive : Accessible.Polite)
        }
    }
    TapHandler { onTapped: notice.on = false }
}
