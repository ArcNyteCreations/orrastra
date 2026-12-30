// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Layouts
import orrastra

Rectangle {
    id: bar
    color: Theme.header
    radius: 6
    implicitHeight: 40
    readonly property var jobs: JSON.parse(App.jobs)

    RowLayout {
        anchors { fill: parent; leftMargin: 8; rightMargin: 12 }
        spacing: 4
        Press { picture: "nodetree"; text: "Nodes"; lit: App.panel === 1; help: Commands.byId.toggle_nodes.help; key: "Shift+F3"; onClicked: App.run("toggle_nodes") }
        Press { picture: "console"; text: "Python"; lit: App.panel === 2; help: Commands.byId.toggle_python.help; key: "Shift+F4"; onClicked: App.run("toggle_python") }
        Rectangle { visible: App.running; implicitWidth: 8; implicitHeight: 8; radius: 4; color: Theme.live; Layout.leftMargin: 6 }
        Text { visible: App.running; text: "A script is running"; color: Theme.dim }
        Press { visible: App.running; picture: "cancel"; size: 14; help: "Stop the script"; key: "Ctrl+."; onClicked: App.run("stop_script") }
        Item { Layout.fillWidth: true }
        Repeater {
            model: bar.jobs.slice(0, 3)
            RowLayout {
                id: job
                required property var modelData
                spacing: 6
                Text { text: job.modelData.name; color: Theme.dim }
                Rectangle {
                    implicitWidth: 90; implicitHeight: 4; radius: 2; color: Theme.field
                    Rectangle { visible: job.modelData.done >= 0; width: parent.width * job.modelData.done; height: 4; radius: 2; color: Theme.live }
                    Rectangle {
                        visible: job.modelData.done < 0
                        width: 24; height: 4; radius: 2; color: Theme.live
                        SequentialAnimation on x { running: job.modelData.done < 0; loops: Animation.Infinite; NumberAnimation { to: 66; duration: 700 } NumberAnimation { to: 0; duration: 700 } }
                    }
                }
                Press { visible: !job.modelData.must; picture: "x"; size: 12; help: "Stop " + job.modelData.name; onClicked: App.stopJob(job.modelData.name) }
            }
        }
        Text { visible: App.meter; text: App.speed; color: Theme.live; Layout.leftMargin: 10; font.features: { "tnum": 1 } }
        Timer { running: App.meter && !App.trial; repeat: true; interval: 500; onTriggered: App.measure() }
    }
}
