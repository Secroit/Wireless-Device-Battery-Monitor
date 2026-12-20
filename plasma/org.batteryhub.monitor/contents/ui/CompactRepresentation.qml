/*
 * The panel part: one icon and percentage per device, like the Windows taskbar strip.
 * SPDX-License-Identifier: GPL-3.0-or-later
 */
import QtQuick
import QtQuick.Layouts
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import org.kde.plasma.components as PlasmaComponents
import org.kde.kirigami as Kirigami

MouseArea {
    id: compact

    readonly property bool vertical: Plasmoid.formFactor === PlasmaCore.Types.Vertical
    readonly property int iconSize: Math.min(Kirigami.Units.iconSizes.smallMedium,
                                             vertical ? width : height)

    Layout.minimumWidth: vertical ? -1 : grid.implicitWidth
    Layout.preferredWidth: vertical ? -1 : grid.implicitWidth
    Layout.minimumHeight: vertical ? grid.implicitHeight : -1
    Layout.preferredHeight: vertical ? grid.implicitHeight : -1

    hoverEnabled: true
    acceptedButtons: Qt.LeftButton | Qt.MiddleButton
    onClicked: mouse => {
        if (mouse.button === Qt.MiddleButton)
            root.refresh();
        else
            root.expanded = !root.expanded;
    }

    // Nothing to show yet, or the daemon is missing: the plain battery icon.
    Kirigami.Icon {
        anchors.centerIn: parent
        width: compact.iconSize
        height: width
        visible: root.devices.length === 0
        source: root.loaded && !root.hub.daemon ? "battery-missing" : "battery-good"
        active: compact.containsMouse
    }

    GridLayout {
        id: grid
        anchors.centerIn: parent
        flow: compact.vertical ? GridLayout.TopToBottom : GridLayout.LeftToRight
        columnSpacing: Kirigami.Units.largeSpacing
        rowSpacing: Kirigami.Units.smallSpacing
        visible: root.devices.length > 0

        Repeater {
            model: root.devices

            delegate: RowLayout {
                id: item
                required property var modelData
                spacing: Kirigami.Units.smallSpacing / 2
                opacity: modelData.connected && !modelData.asleep ? 1.0 : 0.55
                Layout.alignment: Qt.AlignCenter

                Kirigami.Icon {
                    visible: Plasmoid.configuration.showIcons
                    source: item.modelData.icon
                    Layout.preferredWidth: compact.iconSize
                    Layout.preferredHeight: compact.iconSize
                    active: compact.containsMouse
                }
                PlasmaComponents.Label {
                    text: root.percentText(item.modelData)
                    color: root.levelColor(item.modelData)
                    font.bold: item.modelData.low
                    textFormat: Text.PlainText
                }
                // Charging: green bolt; full on power: blue bolt.
                PlasmaComponents.Label {
                    visible: item.modelData.charging || item.modelData.full
                    text: "⚡"
                    color: item.modelData.full || item.modelData.percent >= 100 ? Kirigami.Theme.linkColor : Kirigami.Theme.positiveTextColor
                    textFormat: Text.PlainText
                }
                Kirigami.Icon {
                    visible: Plasmoid.configuration.showConnectionIcon && source !== ""
                    source: root.viaIcon(item.modelData.via)
                    opacity: 0.6
                    Layout.preferredWidth: compact.iconSize * 0.6
                    Layout.preferredHeight: compact.iconSize * 0.6
                }
            }
        }
    }
}
