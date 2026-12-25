#!/usr/bin/env python3
"""Drives MAME's X68000 as a black box: pictures, screen sizes, memory, sound and input, through its command line and Lua console only.

    run_mame.py --mame MAME.EXE --roms DIR --out DIR [--machine x68000|x68kxvi|x68030] [--bios ipl10|ipl11|ipl12|ipl13] [--ram 2M]
                [--disk0 F] [--disk1 F] --frames N [--shot N ...] [--mem N:START:LEN:FILE ...] [--wav FILE] [--hashes FILE]
                [--key FRAME:FIELD:0|1 ...] [--nvram DIR] [--list-fields] [--trace FILE:INSTRUCTIONS]

DIR of --roms holds the owner's X68000 firmware (cgrom.dat, iplrom.dat, iplromxv.dat, iplromco.dat, iplrom30.dat). A private rompath is made in
--out; MAME's own folders are not touched. Pictures are the emulated raster (`-snapview native`), one PNG for each --shot, named
frame_N.png. --hashes writes `frame width height sha1` a line, of the raw pixels, for every frame.
"""
import argparse
import shutil
import subprocess
import sys
from pathlib import Path

LUA = r"""
local shots = {%(shots)s}
local mems = {%(mems)s}
local keys = {%(keys)s}
local last = %(frames)d
local hashes = %(hashes)s
local frame = 0
local scr = manager.machine.screens[":screen"]
local mem = manager.machine.devices[":maincpu"].spaces["program"]
local fields = {}
for tag, port in pairs(manager.machine.ioport.ports) do
  for name, f in pairs(port.fields) do fields[tag .. "/" .. name] = f end
end
if %(list)s then
  local names = {}
  for n, _ in pairs(fields) do names[#names + 1] = n end
  table.sort(names)
  for _, n in ipairs(names) do print("FIELD " .. n) end
end
local hf = hashes and io.open(hashes, "w") or nil
local function sum(s)
  local h = 5381
  for i = 1, #s, 4 do h = ((h * 33) ~ (string.unpack("<I4", s, i))) & 0xFFFFFFFFFFFF end
  return string.format("%%012x", h)
end
sub = emu.add_machine_frame_notifier(function()
  frame = frame + 1
  for _, k in ipairs(keys) do
    if k[1] == frame then
      local f = fields[k[2]]
      if f then f:set_value(k[3]) else print("NOFIELD " .. k[2]) end
    end
  end
  if shots[frame] then scr:snapshot(string.format("frame_%%d.png", frame)) print(string.format("SHOT %%d %%dx%%d hz=%%f", frame, scr.width, scr.height, scr.refresh)) end
  if hf then
    local px, w, h = scr:pixels()
    hf:write(string.format("%%d %%d %%d %%s\n", frame, w, h, sum(px)))
  end
  for _, m in ipairs(mems) do
    if m[1] == frame then
      local f = io.open(m[4], "wb")
      local t = {}
      for a = m[2], m[2] + m[3] - 1 do
        t[#t + 1] = string.char(mem:read_u8(a))
        if #t == 4096 then f:write(table.concat(t)) t = {} end
      end
      f:write(table.concat(t)) f:close()
    end
  end
  if frame >= last then if hf then hf:close() end manager.machine:exit() end
end)
"""


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--mame", required=True)
    ap.add_argument("--roms", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--machine", default="x68000")
    ap.add_argument("--bios", default="ipl10")
    ap.add_argument("--ram", default="2M")
    ap.add_argument("--disk0")
    ap.add_argument("--disk1")
    ap.add_argument("--frames", type=int, required=True)
    ap.add_argument("--shot", type=int, action="append", default=[])
    ap.add_argument("--mem", action="append", default=[])
    ap.add_argument("--key", action="append", default=[])
    ap.add_argument("--wav")
    ap.add_argument("--hashes")
    ap.add_argument("--nvram")
    ap.add_argument("--list-fields", action="store_true")
    ap.add_argument("--trace", help="FILE:N: the debugger's instruction trace of the first N instructions")
    ap.add_argument("--timeout", type=int, default=55)
    a = ap.parse_args()
    out = Path(a.out).resolve()
    romdir = out / "roms" / "x68000"
    romdir.mkdir(parents=True, exist_ok=True)
    for f in Path(a.roms).glob("*.dat"):
        if not (romdir / f.name).exists():
            shutil.copy(f, romdir / f.name)
    q = lambda p: '"' + str(Path(p).resolve()).replace("\\", "/") + '"'
    mems = []
    for m in a.mem:
        n, start, length, f = m.split(":", 3)
        mems.append(f"{{{n}, {int(start, 0)}, {int(length, 0)}, {q(f)}}}")
    keys = []
    for k in a.key:
        n, rest = k.split(":", 1)
        field, v = rest.rsplit(":", 1)
        keys.append(f'{{{n}, "{field}", {v}}}')
    lua = out / "run.lua"
    lua.write_text(LUA % {
        "shots": ", ".join(f"[{n}] = true" for n in a.shot), "mems": ", ".join(mems), "keys": ", ".join(keys), "frames": a.frames,
        "hashes": q(a.hashes) if a.hashes else "nil", "list": "true" if a.list_fields else "false"})
    cmd = [str(Path(a.mame).resolve()), a.machine, "-bios", a.bios, "-ramsize", a.ram, "-rompath", str(out / "roms"), "-autoboot_script", str(lua),
           "-autoboot_delay", "0", "-nothrottle", "-video", "none", "-skip_gameinfo", "-window", "-cfg_directory", str(out / "cfg"),
           "-nvram_directory", str(Path(a.nvram).resolve() if a.nvram else out / "nvram"), "-snapshot_directory", str(out), "-snapview", "native",
           "-seconds_to_run", str(a.frames // 50 + 5)]
    if a.wav:
        cmd += ["-wavwrite", str(Path(a.wav).resolve()), "-samplerate", "48000"]
    else:
        cmd += ["-sound", "none"]
    for n, d in ((0, a.disk0), (1, a.disk1)):
        if d:
            cmd += [f"-flop{n + 1}", str(Path(d).resolve())]
    if a.trace:
        f, n = a.trace.rsplit(":", 1)
        dbg = out / "trace.cmd"
        dbg.write_text(f'trace "{str(Path(f).resolve())}",maincpu,noloop\ngo\n')
        cmd += ["-debug", "-debugger", "none", "-debugscript", str(dbg)]
        cmd[cmd.index("-seconds_to_run") + 1] = n
    r = subprocess.run(cmd, capture_output=True, text=True, errors="replace", timeout=a.timeout, cwd=str(Path(a.mame).resolve().parent))
    for line in (r.stdout + r.stderr).splitlines():
        if line.startswith(("SHOT", "FIELD", "NOFIELD")) or "rror" in line or "Average speed" in line or "[LUA" in line or "WRONG" in line:
            print(line)
    return r.returncode


if __name__ == "__main__":
    sys.exit(main())
