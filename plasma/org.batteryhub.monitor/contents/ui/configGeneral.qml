/*
 * SPDX-License-Identifier: GPL-3.0-or-later
 */
import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import org.kde.kcmutils as KCM

KCM.SimpleKCM {
    property alias cfg_showIcons: showIcons.checked
    property alias cfg_showPercentSign: showPercentSign.checked
    property alias cfg_colorByLevel: colorByLevel.checked
    property alias cfg_showDisconnected: showDisconnected.checked
    property alias cfg_showConnectionIcon: showConnectionIcon.checked
    property alias cfg_deviceFilter: deviceFilter.text
    property alias cfg_updateSeconds: updateSeconds.value
    property alias cfg_command: command.text

    Kirigami.FormLayout {
        QQC2.CheckBox {
            id: showIcons
            Kirigami.FormData.label: i18n("Panel:")
            text: i18n("Show device icons")
        }
        QQC2.CheckBox {
            id: showPercentSign
            text: i18n("Show the % sign")
        }
        QQC2.CheckBox {
            id: colorByLevel
            text: i18n("Colour by level (green / yellow / red)")
        }
        QQC2.CheckBox {
            id: showConnectionIcon
            text: i18n("Show the connection icon (Bluetooth, receiver, cable)")
        }
        QQC2.CheckBox {
            id: showDisconnected
            text: i18n("Keep disconnected devices")
        }

        Item { Kirigami.FormData.isSection: true }

        QQC2.TextField {
            id: deviceFilter
            Kirigami.FormData.label: i18n("Only these devices:")
            placeholderText: i18n("all devices")
            Layout.fillWidth: true
        }
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            opacity: 0.7
            text: i18n("Device keys, separated by commas (copy one from a device's menu in the popup). Add the widget several times, each with one device, to place every device on its own.")
        }

        Item { Kirigami.FormData.isSection: true }

        QQC2.SpinBox {
            id: updateSeconds
            Kirigami.FormData.label: i18n("Look for new readings every:")
            from: 2
            to: 120
            textFromValue: (v) => i18np("%1 second", "%1 seconds", v)
        }
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            opacity: 0.7
            text: i18n("How often the devices themselves are read is set in ~/.config/batteryhub/batteryhub.conf (interval = 300 seconds by default). Plugging a device in or out is noticed at once.")
        }
        QQC2.TextField {
            id: command
            Kirigami.FormData.label: i18n("batteryhubd command:")
            Layout.fillWidth: true
        }
    }
}
