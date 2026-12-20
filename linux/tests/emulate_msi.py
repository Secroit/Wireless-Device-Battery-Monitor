#!/usr/bin/env python3
"""End-to-end test of the hidraw layer without hardware: a fake sysfs tree describes an MSI
Versa 300 Elite Wireless receiver (0DB0:9E22, interface 1, vendor page FF0D, 64-byte reports) whose
"hidraw node" is a pseudo-terminal. This script plays the mouse: it answers the driver's battery
request (00 0F 20) with a status frame of 73 %, charging. Then `batteryhubd json` must list it.

    python3 tests/emulate_msi.py target/debug/batteryhubd
"""
import json, os, pty, subprocess, sys, tempfile, threading, tty

exe = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "target/debug/batteryhubd")
root = tempfile.mkdtemp(prefix="bh-emu-")
sys_root, dev_root = os.path.join(root, "sys"), os.path.join(root, "dev")

# 06 0D FF  Usage Page (FF0D) / 09 B0 Usage / A1 01 Collection (Application)
# 15 00 26 FF 00 75 08 95 40  logical 0..255, 8 bits x 64 / 09 01 81 02 Input / 09 02 91 02 Output / C0
desc = bytes.fromhex("060DFF09B0A1011500 26FF00 7508 9540 0901 8102 0902 9102 C0".replace(" ", ""))

usb = os.path.join(sys_root, "devices/pci0000:00/usb1/1-3")
intf = os.path.join(usb, "1-3:1.1")
hid = os.path.join(intf, "0003:0DB0:9E22.0007")
os.makedirs(hid)
open(os.path.join(usb, "idVendor"), "w").write("0db0\n")
open(os.path.join(usb, "idProduct"), "w").write("9e22\n")
open(os.path.join(usb, "product"), "w").write("VERSA 300 ELITE WIRELESS\n")
open(os.path.join(usb, "bcdDevice"), "w").write("0100\n")
open(os.path.join(intf, "bInterfaceNumber"), "w").write("01\n")
open(os.path.join(hid, "uevent"), "w").write("HID_ID=0003:00000DB0:00009E22\nHID_NAME=MSI VERSA 300 ELITE WIRELESS\n")
open(os.path.join(hid, "report_descriptor"), "wb").write(desc)
os.makedirs(os.path.join(sys_root, "class/hidraw/hidraw0"))
os.symlink(hid, os.path.join(sys_root, "class/hidraw/hidraw0/device"))

master, slave = pty.openpty()
tty.setraw(slave)
os.makedirs(dev_root)
os.symlink(os.ttyname(slave), os.path.join(dev_root, "hidraw0"))

requests = []
def mouse():
    while True:
        try:
            data = os.read(master, 4096)
        except OSError:
            return
        requests.append(data.hex())
        # The driver writes report ID 0 + 64 bytes (the kernel would drop the 0 for the device).
        if data[:3] == b"\x00\x0f\x20":
            frame = bytearray(64)
            frame[0:2] = b"\x0f\x20"
            frame[14] = 0x80 | 73
            os.write(master, bytes(frame))
threading.Thread(target=mouse, daemon=True).start()

env = dict(os.environ, BH_SYSFS_ROOT=sys_root, BH_DEV_ROOT=dev_root, XDG_CONFIG_HOME=os.path.join(root, "cfg"),
           XDG_DATA_HOME=os.path.join(root, "data"), XDG_RUNTIME_DIR=os.path.join(root, "run"),
           DBUS_SYSTEM_BUS_ADDRESS="unix:path=/nonexistent", DBUS_SESSION_BUS_ADDRESS="unix:path=/nonexistent")
dump = subprocess.run([exe, "dump"], env=env, capture_output=True, text=True, timeout=30).stdout
print(dump)
out = subprocess.run([exe, "json"], env=env, capture_output=True, text=True, timeout=60)
print(out.stdout, out.stderr)
devices = json.loads(out.stdout)
print("requests seen:", [r[:12] for r in requests])
msi = [d for d in devices if d["key"] == "msi:9E22"]
assert msi, "the MSI mouse was not read"
d = msi[0]
assert d["percent"] == 73 and d["charging"] and d["kind"] == "mouse", d
assert "0db0" not in dump.lower() or "FF0D:00B0" in dump, dump
print("OK: MSI Versa 300 Elite read through the emulated hidraw node:", d["name"], d["percent"], "% charging")

# ---- the daemon: status file, refresh on SIGUSR1, history kept on exit
import signal, time
d = subprocess.Popen([exe, "run"], env=env, stderr=subprocess.PIPE, text=True)
time.sleep(3)
st = json.loads(subprocess.run([exe, "status"], env=env, capture_output=True, text=True).stdout)
assert st["daemon"] and st["devices"][0]["percent"] == 73, st
n = len(requests)
assert subprocess.run([exe, "refresh"], env=env).returncode == 0
time.sleep(2)
assert len(requests) > n, "refresh did not read the mouse again"
d.send_signal(signal.SIGTERM)
d.wait(timeout=10)
hist = os.path.join(root, "data/batteryhub/Linux/History.bin")
assert os.path.getsize(hist) > 4 and open(hist, "rb").read(4) == b"BHH2", "history not saved"
st = json.loads(subprocess.run([exe, "status"], env=env, capture_output=True, text=True).stdout)
assert not st["daemon"]
print("OK: daemon wrote the status, re-read on refresh and saved the history on exit")
