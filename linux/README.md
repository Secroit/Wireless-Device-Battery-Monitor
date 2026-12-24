# BatteryHub for Linux: CachyOS / Arch, KDE Plasma 6

Battery levels of your wireless mouse, headset, keyboard and controller on the Plasma panel. This is a
Linux port of BatteryHub. It uses the **same device protocol drivers as the Windows edition**: all
driver files in `../src/drivers` (227 in 3.0, subfolders included) are compiled unchanged.

```
🎧 72%  🖱 71%  🎮 12%  🎧 64%        ← panel
```

Click the widget for a card per device. Each card shows the level, the estimated time left, the
connection, and a chart of the last 12 hours with a dashed forecast of the next 12. The 7-day history
and the time-left estimate use the Windows edition's own `history.rs` and `stats.rs`.

## Install (CachyOS / Arch)

```sh
git clone https://github.com/<you>/Wireless-Device-Battery-Monitor.git
cd Wireless-Device-Battery-Monitor/packaging/arch
makepkg -si
systemctl --user enable --now batteryhubd
```

Then right-click the panel, choose **Add or Manage Widgets…**, and add **BatteryHub**. Replug your
receivers once (or reboot) so the new udev permissions apply.

The package installs:

| File | What it does |
|---|---|
| `/usr/bin/batteryhubd` | the daemon and command-line tool |
| `/usr/lib/systemd/user/batteryhubd.service` | starts it with your session |
| `/usr/lib/udev/rules.d/70-batteryhub.rules` | lets the logged-in user open the HID devices of supported vendors (and nothing else) |
| `/usr/share/plasma/plasmoids/org.batteryhub.monitor` | the panel widget |

## Where the readings come from

1. **BatteryHub's own drivers over hidraw.** Logitech, Razer, SteelSeries, HyperX, Corsair, ASUS
   ROG, Pulsar, ATK, VXE, Attack Shark, Aula, MCHOSE, Turtle Beach, Audeze… These are the same
   drivers as on Windows. Linux has one `/dev/hidrawN` node per interface, where Windows has one
   handle per top-level collection, so `src/hid.rs` splits every report descriptor into its
   collections (`src/hidparse.rs`). Each driver therefore sees the same usages, report lengths and
   paths it sees on Windows.
2. **UPower.** It covers whatever the kernel and BlueZ already report: Bluetooth headsets and earbuds,
   PlayStation / Xbox / Switch controllers, Logitech devices through `hid-logitech-hidpp`, HID
   battery usages, Wacom pens. A device that one of BatteryHub's drivers already reads is not listed
   twice.
3. **USB serial ports** (`/dev/ttyACM*`, termios). These are for the ATK N9 headsets, the Sony INZONE
   and the Razer Kraken V3 Pro.

### Not ported yet

These parts use Windows-only APIs. Their Linux versions are in `src/stubs/`.

* Bluetooth RFCOMM and Bluetooth LE GATT reads (Sony, Nothing, Soundcore, Galaxy Buds, Oppo
  sessions, AirPods broadcasts, Moto Buds…). BlueZ' own battery level is shown for these devices
  instead, when the device reports one.
* XInput and the Xbox GIP headset driver. Use `xpadneo` or `xone`: their batteries come through
  UPower.
* The CPU/GPU/RAM/network widgets of the Windows edition. Plasma has its own System Monitor widgets.

## Command line

```
batteryhubd status        what the widget shows (JSON)
batteryhubd json          one read of every device, without the daemon
batteryhubd refresh       read everything now (middle-click on the widget does the same)
batteryhubd dump          HID collections: attach this to a device request
batteryhubd set KEY VALUE change a setting
```

## Settings: `~/.config/batteryhub/batteryhub.conf`

```ini
interval = 300                       # seconds between reads (60..3600); plugging in is noticed at once
notify = true                        # low-battery notifications
warn = 15                            # default warning level, %
warn.logitech:c547:2 = 20            # per device (0 = no notification)
name.logitech:c547:2 = Work mouse    # rename
hide.upower:ps-controller = true     # leave a device out
upower = true                        # also show UPower's devices
WirelessBattery.IgnoreDevices = 046D:C547   # never open these HID devices
```

The widget's popup menu sets rename, warning level and hide for you. To give every device its own
widget, add the widget several times and set **Only these devices** in each one's settings.

## Building and testing

```sh
cd linux
cargo build --release
cargo test --lib                              # 759 tests, the upstream driver tests included
python3 tests/emulate_msi.py target/release/batteryhubd
```

`tests/emulate_msi.py` builds a fake sysfs tree and plays an MSI Versa 300 Elite Wireless receiver
on a pseudo-terminal. The unchanged upstream `msi.rs` driver then reads it end to end through the
hidraw layer, and the daemon's status file, refresh and history are checked.

To work on the widget without reinstalling the package:

```sh
kpackagetool6 -t Plasma/Applet -u plasma/org.batteryhub.monitor   # or -i the first time
plasmoidviewer -a org.batteryhub.monitor
```

## Updating from upstream

`build.rs` copies the whole `../src/drivers` tree, so new upstream drivers are compiled
automatically. A driver that starts needing Windows-only APIs either gets a Linux stand-in for
those calls in `shims/windows` (named mutexes, timers and clocks are there), or an entry in
`LINUX_REPLACED` and a file in `src/stubs/`.
`src/device.rs` is a copy of `../src/device.rs` without the COM setup. Keep the two in step when
updating. Regenerate the udev rules for new vendors with `python3 linux/tools/gen-udev-rules.py`.
