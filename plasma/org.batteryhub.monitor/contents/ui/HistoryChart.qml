/*
 * The hover card's chart from the Windows edition: the last 12 hours with now in the middle and a
 * dashed forecast of the next 12; charging in blue. Stretches without readings stay empty.
 * SPDX-License-Identifier: GPL-3.0-or-later
 */
import QtQuick
import org.kde.kirigami as Kirigami

Canvas {
    id: chart

    property var device
    property real now: Date.now() / 1000
    readonly property real span: 12 * 3600

    implicitHeight: Kirigami.Units.gridUnit * 3.5

    onDeviceChanged: requestPaint()
    onWidthChanged: requestPaint()
    onHeightChanged: requestPaint()
    Connections {
        target: Kirigami.Theme
        function onTextColorChanged() { chart.requestPaint(); }
    }

    function xAt(t) { return (t - (now - span)) / (2 * span) * width; }
    function yAt(level) { return height - 2 - level / 100 * (height - 4); }

    onPaint: {
        const ctx = getContext("2d");
        ctx.reset();
        const text = Kirigami.Theme.textColor;
        const discharge = Qt.rgba(text.r, text.g, text.b, 0.75);
        const charge = Kirigami.Theme.highlightColor;

        // grid: 0 / 50 / 100 % and the "now" line
        ctx.globalAlpha = 0.15;
        ctx.strokeStyle = text;
        ctx.lineWidth = 1;
        for (const l of [0, 50, 100]) {
            ctx.beginPath(); ctx.moveTo(0, yAt(l)); ctx.lineTo(width, yAt(l)); ctx.stroke();
        }
        ctx.globalAlpha = 0.4;
        ctx.beginPath(); ctx.moveTo(width / 2, 0); ctx.lineTo(width / 2, height); ctx.stroke();
        ctx.globalAlpha = 1;

        if (!device || !device.history)
            return;
        const pts = device.history.filter(p => p[0] >= now - span - 3600);
        ctx.lineWidth = 2;
        ctx.lineJoin = "round";
        for (let i = 1; i < pts.length; i++) {
            const a = pts[i - 1], b = pts[i];
            if (b[2] & 2) continue;           // a new stretch: nothing measured in between
            ctx.strokeStyle = (a[2] & 1) ? charge : discharge;
            ctx.beginPath();
            ctx.moveTo(xAt(a[0]), yAt(a[1]));
            ctx.lineTo(xAt(b[0]), yAt(a[1]));     // levels are steps: they hold until the next reading
            ctx.lineTo(xAt(b[0]), yAt(b[1]));
            ctx.stroke();
        }
        // from the last reading to now
        if (pts.length > 0 && device.connected && device.percent >= 0) {
            const last = pts[pts.length - 1];
            ctx.strokeStyle = device.charging ? charge : discharge;
            ctx.beginPath();
            ctx.moveTo(xAt(last[0]), yAt(last[1]));
            ctx.lineTo(width / 2, yAt(last[1]));
            ctx.lineTo(width / 2, yAt(device.percent));
            ctx.stroke();
        }
        // forecast
        if (device.hoursLeft && device.percent >= 0 && device.connected) {
            const hours = device.hoursLeft;
            const rate = device.charging ? (100 - device.percent) / hours : device.percent / hours; // % per hour
            const end = Math.min(span, hours * 3600);
            const endLevel = device.charging ? Math.min(100, device.percent + rate * end / 3600)
                                             : Math.max(0, device.percent - rate * end / 3600);
            ctx.strokeStyle = device.charging ? charge : discharge;
            ctx.globalAlpha = 0.7;
            ctx.setLineDash([4, 4]);
            ctx.beginPath();
            ctx.moveTo(width / 2, yAt(device.percent));
            ctx.lineTo(xAt(now + end), yAt(endLevel));
            if (end < span)
                ctx.lineTo(width, yAt(endLevel));
            ctx.stroke();
            ctx.setLineDash([]);
            ctx.globalAlpha = 1;
        }
    }
}
