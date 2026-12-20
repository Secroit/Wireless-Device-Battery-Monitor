/*
 * BatteryHub for KDE Plasma 6: battery levels of wireless devices on the panel.
 * The readings come from the batteryhubd daemon (systemd user service); this widget runs
 * `batteryhubd status` every few seconds and shows what it prints.
 * SPDX-License-Identifier: GPL-3.0-or-later
 */
import QtQuick
import QtQuick.Layouts
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import org.kde.plasma.components as PlasmaComponents
import org.kde.plasma.plasma5support as Plasma5Support
import org.kde.kirigami as Kirigami

PlasmoidItem {
    id: root

    property var hub: ({ daemon: false, devices: [] })
    property bool loaded: false
    readonly property string cmd: Plasmoid.configuration.command || "batteryhubd"
    readonly property var filterKeys: (Plasmoid.configuration.deviceFilter || "").split(",").map(s => s.trim()).filter(s => s.length > 0)

    /// The devices this widget shows.
    readonly property var devices: {
        const all = (hub && hub.devices) ? hub.devices : [];
        return all.filter(d => (filterKeys.length === 0 || filterKeys.indexOf(d.key) >= 0)
                               && (d.connected || Plasmoid.configuration.showDisconnected));
    }
    readonly property bool anyLow: devices.some(d => d.low)

    function shellQuote(s) {
        return "'" + String(s).replace(/'/g, "'\\''") + "'";
    }
    function run(args) {
        runner.connectSource(cmd + " " + args.map(shellQuote).join(" "));
    }
    function refresh() {
        run(["refresh"]);
        poll.restart();
    }
    function setOption(key, value) {
        run(["set", key, String(value)]);
    }

    function percentText(d) {
        if (d.percent < 0)
            return d.level !== "" ? d.level : "–";
        return d.percent + (Plasmoid.configuration.showPercentSign ? "%" : "");
    }
    function levelColor(d) {
        if (d.low)
            return Kirigami.Theme.negativeTextColor;
        if (Plasmoid.configuration.colorByLevel && d.percent >= 0) {
            if (d.percent <= d.warn * 2)
                return Kirigami.Theme.neutralTextColor;
            return Kirigami.Theme.positiveTextColor;
        }
        return Kirigami.Theme.textColor;
    }
    function viaIcon(via) {
        const v = (via || "").toLowerCase();
        if (v.indexOf("bluetooth") >= 0) return "network-bluetooth";
        if (v.indexOf("cable") >= 0 || v === "usb") return "drive-removable-media-usb";
        if (v.indexOf("receiver") >= 0 || v.indexOf("2.4") >= 0 || v.indexOf("wireless") >= 0) return "network-wireless";
        return "";
    }
    function summary(d) {
        let s = d.name + ": " + percentText(d);
        if (d.charging) s += " ⚡";
        if (!d.connected) s += " (" + i18n("disconnected") + ")";
        else if (d.asleep) s += " (" + i18n("asleep") + ")";
        if (d.timeLeft) s += ", " + d.timeLeft;
        return s;
    }

    Plasmoid.icon: anyLow ? "battery-caution" : "battery-good"
    Plasmoid.status: devices.length > 0 ? PlasmaCore.Types.ActiveStatus : PlasmaCore.Types.PassiveStatus
    toolTipMainText: i18n("BatteryHub")
    toolTipSubText: {
        if (!loaded) return i18n("Reading devices…");
        if (!hub.daemon) return i18n("The batteryhubd service is not running.");
        if (devices.length === 0) return i18n("No wireless devices found.");
        return devices.map(summary).join("\n");
    }

    preferredRepresentation: compactRepresentation
    compactRepresentation: CompactRepresentation {}
    fullRepresentation: FullRepresentation {}

    Plasmoid.contextualActions: [
        PlasmaCore.Action {
            text: i18n("Refresh devices now")
            icon.name: "view-refresh"
            onTriggered: root.refresh()
        }
    ]

    Plasma5Support.DataSource {
        id: runner
        engine: "executable"
        connectedSources: []
        onNewData: (source, data) => {
            disconnectSource(source);
            if (source.indexOf(" status") < 0)
                return;
            try {
                const parsed = JSON.parse(data["stdout"]);
                if (parsed && Array.isArray(parsed.devices)) {
                    root.hub = parsed;
                    root.loaded = true;
                }
            } catch (e) {
                root.hub = { daemon: false, devices: [], error: String(data["stderr"] || e) };
                root.loaded = true;
            }
        }
    }

    Timer {
        id: poll
        interval: Math.max(2, Plasmoid.configuration.updateSeconds) * 1000
        running: true
        repeat: true
        triggeredOnStart: true
        onTriggered: runner.connectSource(root.cmd + " status")
    }
}
