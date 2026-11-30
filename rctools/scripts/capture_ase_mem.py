#!/usr/bin/env python3
"""Captures a memory range from ASE (Atari System Emulator, https://github.com/thebitculture/ase), the second reference for the
Atari ST probes: boots a floppy with the given TOS image, lets it run, has ASE save a machine snapshot (its F11 key) and writes
`length` bytes of RAM from `addr` to OUT. Windows only (ASE has no command-line dump: the key is sent to its window).

    capture_ase_mem.py ROM FLOPPY SECONDS ADDR LENGTH OUT [--ase PATH] [--machine st|megast|ste] [--ram KIB]
                       [--mono] [--slice N]

ASE runs as a black box (GPL-3.0; nothing of it is copied): it is started with `--altconfig` (a configuration made here from the
user's own, `%APPDATA%\\ASE\\config.json`, with the machine, the TOS image, maximum speed and a snapshot folder of our own),
`--floppy` and `--maxspeed=true`. SECONDS is wall-clock time to let it run before the snapshot; the probes park in a loop when
they are done, so more time does no harm. A snapshot (`ASESNAP2`) holds the RAM uncompressed after a `MEM ` tag, a length and
the RAM size; the bytes are read from there. Standard library only.
"""
import argparse
import ctypes
import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

MODELS = {"st": 0, "megast": 1, "ste": 2}
# ASE's RAMConfiguration index for the RAM sizes it offers ([O] its MEM chunk: 2 is 2 MB on the STE; see main()).
RAM_CONFIGS = {512: 0, 1024: 1, 2048: 2, 4096: 3}

user32 = ctypes.windll.user32 if os.name == "nt" else None
WM_KEYDOWN, WM_KEYUP, VK_F11 = 0x0100, 0x0101, 0x7A


def windows_of(pid):
    found = []

    @ctypes.WINFUNCTYPE(ctypes.c_bool, ctypes.c_void_p, ctypes.c_void_p)
    def each(hwnd, _):
        p = ctypes.c_ulong()
        user32.GetWindowThreadProcessId(ctypes.c_void_p(hwnd), ctypes.byref(p))
        if p.value == pid and user32.IsWindowVisible(ctypes.c_void_p(hwnd)):
            found.append(hwnd)
        return True

    user32.EnumWindows(each, None)
    return found


def press_f11(pid):
    """The F11 key to ASE's window: brought to the front and pressed, as a user would."""
    hwnds = windows_of(pid)
    if not hwnds:
        return False
    hwnd = ctypes.c_void_p(hwnds[0])
    user32.ShowWindow(hwnd, 9)
    user32.SetForegroundWindow(hwnd)
    time.sleep(0.5)
    scan = user32.MapVirtualKeyW(VK_F11, 0)
    user32.keybd_event(VK_F11, scan, 0, 0)
    time.sleep(0.12)
    user32.keybd_event(VK_F11, scan, 2, 0)
    return True


def ram_of(snapshot):
    data = snapshot.read_bytes()
    if not data.startswith(b"ASESNAP"):
        raise SystemExit(f"{snapshot}: not an ASE snapshot")
    at = data.find(b"MEM ")
    if at < 0:
        raise SystemExit(f"{snapshot}: no MEM chunk")
    _length, size = struct.unpack(">II", data[at + 4:at + 12])
    return data[at + 12:at + 12 + size]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("rom")
    ap.add_argument("floppy")
    ap.add_argument("seconds", type=float)
    ap.add_argument("addr")
    ap.add_argument("length", type=int)
    ap.add_argument("out")
    ap.add_argument("--ase", default=os.environ.get("RC_ASE", "ASE.exe"))
    ap.add_argument("--machine", default="st", choices=sorted(MODELS))
    ap.add_argument("--ram", type=int, default=1024, choices=sorted(RAM_CONFIGS), help="KiB")
    ap.add_argument("--mono", action="store_true")
    ap.add_argument("--slice", type=int, default=None, help="ASE's CpuSyncSliceCycles (its default 4)")
    a = ap.parse_args()
    if os.name != "nt":
        raise SystemExit("capture_ase_mem.py drives ASE's window and runs on Windows only")
    base = Path(os.environ.get("APPDATA", "")) / "ASE" / "config.json"
    cfg = json.loads(base.read_text()) if base.exists() else {}
    with tempfile.TemporaryDirectory() as tmp:
        snaps = Path(tmp) / "snaps"
        snaps.mkdir()
        cfg.update({
            "TOSPath": str(Path(a.rom).resolve()),
            "STModel": MODELS[a.machine],
            "RAMConfiguration": RAM_CONFIGS[a.ram],
            "MaxSpeed": True,
            "FloppyImagePath": "",
            "MonochromeMonitor": a.mono,
            "FullScreen": False,
            "CheckForUpdates": False,
            "DisableCrtEffects": True,
            "SnapshotsPath": str(snaps),
            "ScreenshotsPath": str(snaps),
            "TimeWarpSeconds": 0,
        })
        if a.slice is not None:
            cfg["CpuSyncSliceCycles"] = a.slice
        conf = Path(tmp) / "config.json"
        conf.write_text(json.dumps(cfg, indent=2))
        # The floppy is copied: a probe that writes to its disk leaves the original alone.
        disk = Path(tmp) / Path(a.floppy).name
        shutil.copyfile(a.floppy, disk)
        ase = Path(a.ase)
        proc = subprocess.Popen([str(ase), f"--altconfig={conf}", f"--floppy={disk}", "--maxspeed=true"],
                                cwd=str(ase.parent), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            time.sleep(a.seconds)
            snap = None
            for _ in range(5):
                if not press_f11(proc.pid):
                    time.sleep(1)
                    continue
                for _ in range(40):
                    time.sleep(0.25)
                    got = sorted(snaps.glob("*.snap"))
                    if got and got[-1].stat().st_size > 0:
                        time.sleep(0.5)
                        snap = got[-1]
                        break
                if snap:
                    break
            if not snap:
                raise SystemExit("ASE saved no snapshot (its window did not take the key)")
            ram = ram_of(snap)
        finally:
            proc.kill()
            proc.wait()
    addr = int(a.addr, 0)
    Path(a.out).write_bytes(ram[addr:addr + a.length])
    print(f"{a.out}: {a.length} bytes from {addr:#x} (RAM {len(ram)} bytes)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
