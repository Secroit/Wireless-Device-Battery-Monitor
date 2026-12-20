/*
 * The popup: a card per device with its level, time left, connection and chart, and a menu to
 * rename it, set its warning level or hide it.
 * SPDX-License-Identifier: GPL-3.0-or-later
 */
import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as QQC2
import org.kde.plasma.plasmoid
import org.kde.plasma.components as PlasmaComponents
import org.kde.plasma.extras as PlasmaExtras
import org.kde.kirigami as Kirigami

PlasmaExtras.Representation {
    id: full

    Layout.minimumWidth: Kirigami.Units.gridUnit * 18
    Layout.preferredWidth: Kirigami.Units.gridUnit * 22
    Layout.minimumHeight: Kirigami.Units.gridUnit * 10
    Layout.preferredHeight: Math.min(Kirigami.Units.gridUnit * 34, list.contentHeight + header.implicitHeight + Kirigami.Units.gridUnit * 4)

    collapseMarginsHint: true

    header: PlasmaExtras.PlasmoidHeading {
        RowLayout {
            anchors.fill: parent
            Kirigami.Heading {
                Layout.fillWidth: true
                level: 3
                text: i18n("Wireless devices")
            }
            PlasmaComponents.ToolButton {
                icon.name: "view-refresh"
                display: QQC2.AbstractButton.IconOnly
                text: i18n("Refresh devices now")
                onClicked: root.refresh()
                PlasmaComponents.ToolTip { text: parent.text }
            }
        }
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: Kirigami.Units.smallSpacing

        Kirigami.InlineMessage {
            Layout.fillWidth: true
            visible: root.loaded && !root.hub.daemon
            type: Kirigami.MessageType.Warning
            text: i18n("The BatteryHub service is not running. Start it with:\nsystemctl --user enable --now batteryhubd")
        }
        Kirigami.InlineMessage {
            Layout.fillWidth: true
            visible: root.hub.daemon && root.hub.permissionProblem === true
            type: Kirigami.MessageType.Information
            text: i18n("BatteryHub cannot open your USB receivers yet, so only devices the kernel reports are shown. Install the udev rules (the package does this), then replug the receiver.")
        }

        PlasmaComponents.ScrollView {
            Layout.fillWidth: true
            Layout.fillHeight: true

            ListView {
                id: list
                model: root.devices
                spacing: Kirigami.Units.smallSpacing
                clip: true

                PlasmaExtras.PlaceholderMessage {
                    anchors.centerIn: parent
                    width: parent.width - Kirigami.Units.gridUnit * 2
                    visible: list.count === 0 && root.hub.daemon
                    iconName: "battery-missing"
                    text: i18n("No wireless devices found")
                    explanation: i18n("Switch your device on or plug in its receiver. Not listed? Run “batteryhubd dump” and request it on GitHub.")
                }

                delegate: PlasmaComponents.ItemDelegate {
                    id: card
                    required property var modelData
                    width: ListView.view.width
                    hoverEnabled: true
                    down: false
                    property bool editing: false

                    contentItem: ColumnLayout {
                        spacing: Kirigami.Units.smallSpacing

                        RowLayout {
                            spacing: Kirigami.Units.largeSpacing
                            Kirigami.Icon {
                                source: card.modelData.icon
                                Layout.preferredWidth: Kirigami.Units.iconSizes.medium
                                Layout.preferredHeight: Kirigami.Units.iconSizes.medium
                            }
                            ColumnLayout {
                                Layout.fillWidth: true
                                spacing: 0
                                PlasmaComponents.Label {
                                    Layout.fillWidth: true
                                    visible: !card.editing
                                    text: card.modelData.name
                                    font.bold: true
                                    elide: Text.ElideRight
                                    textFormat: Text.PlainText
                                }
                                PlasmaComponents.TextField {
                                    id: nameField
                                    Layout.fillWidth: true
                                    visible: card.editing
                                    text: card.modelData.name
                                    onAccepted: {
                                        root.setOption("name." + card.modelData.key, text.trim());
                                        card.editing = false;
                                    }
                                    Keys.onEscapePressed: card.editing = false
                                }
                                PlasmaComponents.Label {
                                    Layout.fillWidth: true
                                    opacity: 0.7
                                    elide: Text.ElideRight
                                    textFormat: Text.PlainText
                                    text: {
                                        const d = card.modelData;
                                        let parts = [];
                                        if (d.via) parts.push(d.via);
                                        if (!d.connected) parts.push(i18n("disconnected"));
                                        else if (d.asleep) parts.push(i18n("asleep, last known level"));
                                        else if (d.charging) parts.push(d.full ? i18n("full") : i18n("charging"));
                                        return parts.join(" · ");
                                    }
                                }
                            }
                            ColumnLayout {
                                spacing: 0
                                PlasmaComponents.Label {
                                    Layout.alignment: Qt.AlignRight
                                    text: root.percentText(card.modelData) + (card.modelData.charging ? " ⚡" : "")
                                    color: root.levelColor(card.modelData)
                                    font.pointSize: Kirigami.Theme.defaultFont.pointSize * 1.4
                                    textFormat: Text.PlainText
                                }
                                PlasmaComponents.Label {
                                    Layout.alignment: Qt.AlignRight
                                    visible: text !== ""
                                    text: card.modelData.timeLeft
                                    opacity: 0.7
                                    font: Kirigami.Theme.smallFont
                                    textFormat: Text.PlainText
                                }
                            }
                            PlasmaComponents.ToolButton {
                                icon.name: "overflow-menu"
                                display: QQC2.AbstractButton.IconOnly
                                text: i18n("Device options")
                                onClicked: menu.popup()

                                PlasmaComponents.Menu {
                                    id: menu
                                    PlasmaComponents.MenuItem {
                                        text: i18n("Rename…")
                                        icon.name: "edit-rename"
                                        onTriggered: { card.editing = true; nameField.forceActiveFocus(); nameField.selectAll(); }
                                    }
                                    PlasmaComponents.MenuItem {
                                        text: i18n("Original name")
                                        icon.name: "edit-undo"
                                        onTriggered: root.setOption("name." + card.modelData.key, "")
                                    }
                                    PlasmaComponents.MenuSeparator {}
                                    PlasmaComponents.Menu {
                                        title: i18n("Warning level")
                                        Repeater {
                                            model: [50, 40, 30, 20, 15, 10, 5, 0]
                                            PlasmaComponents.MenuItem {
                                                required property int modelData
                                                text: modelData === 0 ? i18n("No notification") : modelData + "%"
                                                checkable: true
                                                checked: card.modelData.warn === modelData
                                                onTriggered: root.setOption("warn." + card.modelData.key, modelData)
                                            }
                                        }
                                    }
                                    PlasmaComponents.MenuItem {
                                        text: i18n("Show only this device in a new widget: copy its key")
                                        icon.name: "edit-copy"
                                        onTriggered: clipboardHelper.copyText(card.modelData.key)
                                    }
                                    PlasmaComponents.MenuSeparator {}
                                    PlasmaComponents.MenuItem {
                                        text: i18n("Hide this device")
                                        icon.name: "view-hidden"
                                        onTriggered: root.setOption("hide." + card.modelData.key, "true")
                                    }
                                }
                            }
                        }

                        // Earbuds: each bud (and the case)
                        PlasmaComponents.Label {
                            visible: !!card.modelData.buds
                            textFormat: Text.PlainText
                            text: {
                                const b = card.modelData.buds;
                                if (!b) return "";
                                const one = (n, v, c) => n + " " + (v < 0 ? "–" : v + "%") + (c ? " ⚡" : "");
                                let s = one(i18n("L"), b.left, b.leftCharging) + "    " + one(i18n("R"), b.right, b.rightCharging);
                                if (b["case"] !== null && b["case"] !== undefined) s += "    " + i18n("case") + " " + b["case"] + "%";
                                return s;
                            }
                        }
                        PlasmaComponents.Label {
                            visible: text !== "" && !card.modelData.buds
                            Layout.fillWidth: true
                            text: card.modelData.detail
                            opacity: 0.7
                            wrapMode: Text.Wrap
                            textFormat: Text.PlainText
                        }

                        PlasmaComponents.ProgressBar {
                            Layout.fillWidth: true
                            visible: card.modelData.percent >= 0
                            from: 0
                            to: 100
                            value: Math.max(0, card.modelData.percent)
                        }

                        HistoryChart {
                            Layout.fillWidth: true
                            device: card.modelData
                            now: (root.hub.updated || Date.now() / 1000)
                        }
                        RowLayout {
                            Layout.fillWidth: true
                            opacity: 0.5
                            PlasmaComponents.Label { text: i18n("−12 h"); font: Kirigami.Theme.smallFont }
                            Item { Layout.fillWidth: true }
                            PlasmaComponents.Label { text: i18n("now"); font: Kirigami.Theme.smallFont }
                            Item { Layout.fillWidth: true }
                            PlasmaComponents.Label { text: i18n("+12 h"); font: Kirigami.Theme.smallFont }
                        }
                    }
                }
            }
        }
    }

    // Copying through a hidden text field keeps the widget free of extra modules.
    TextEdit {
        id: clipboardHelper
        visible: false
        function copyText(s) { text = s; selectAll(); copy(); }
    }
}
