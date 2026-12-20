# BatteryHub for CachyOS / Arch Linux and KDE Plasma 6: installation

Run everything as your normal user, in Konsole (fish, bash or zsh). It takes about 10 minutes, mostly compiling.

## 1. Unpack

```bash
cd ~/Downloads
unzip BatteryHub-Linux-KDE.zip
cd Wireless-Device-Battery-Monitor
```

## 2. Build and install

```bash
sudo pacman -S --needed base-devel rust unzip     # if "rust" conflicts with "rustup": skip it, run `rustup default stable`
cd packaging/arch
makepkg -si                                        # answer Y to install batteryhub-plasma
```

## 3. Start it and add the widget

```bash
systemctl --user enable --now batteryhubd          # no sudo
```

1. Unplug your USB receivers and cables and plug them back in (or reboot), so the new permissions apply.
2. Right-click the panel, choose **Add or Manage Widgets…**, search for **BatteryHub** and drag it onto the panel.
   If it isn't listed, run `systemctl --user restart plasma-plasmashell`.

## 4. Check

```bash
batteryhubd json
```

The **Pulsar eS Xlite** shows as one entry on the eS LINK dongle (3710:5602) or on its cable (3710:9604).
The level moves in 5% steps, and a ⚡ shows while it charges on the cable. On the dongle it is called "Pulsar eS mouse"
until the cable has been plugged in once.

## Troubleshooting

| What you see | What to do |
|---|---|
| Service not running | `systemctl --user enable --now batteryhubd`; `systemctl --user status batteryhubd` |
| Cannot open USB receivers | replug the receiver or reboot |
| Device missing | `batteryhubd refresh`; still missing: send the output of `batteryhubd dump` |
| Device shows disconnected | send the output of `env BH_DEBUG=1 batteryhubd json` |
| Widget not in the list | `systemctl --user restart plasma-plasmashell` |
| Live log | `journalctl --user -u batteryhubd -f` |

Settings are in the widget (the ⋮ menu on each device's card, and right-click → Configure) and in
`~/.config/batteryhub/batteryhub.conf` (`interval`, `notify`, `warn`, `upower`). See `linux/README.md`.

## Update and uninstall

Update: unzip the new version over the old folder, then run `makepkg -si` in `packaging/arch` again,
followed by `systemctl --user restart batteryhubd` and `systemctl --user restart plasma-plasmashell`.

Uninstall: `systemctl --user disable --now batteryhubd`, then `sudo pacman -R batteryhub-plasma`.
To also delete the history and settings: `rm -r ~/.local/share/batteryhub ~/.config/batteryhub`.
