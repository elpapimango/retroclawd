"""Enters one code through the real menu of a Game Genie or an Action Replay, here and in Genesis Plus GX, with the same pad presses,
and compares the pictures at the end.

    python cheat_cart.py genie|replay GAME.md ADDRESS DATA --system DIR (ggenie.bin, areplay.bin) --core DLL --rcdd EXE --out DIR
                         [--frames N]
"""
import argparse, os, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
LETTERS = "ABCDEFGHJKLMNPRSTVWXYZ0123456789"
ROWS = [" ABCDEFGHJK ", "LMNPRSTVWXYZ", " 0123456789 "]


def genie(address, data):
    bits = {c: address >> (23 - n) & 1 for n, c in enumerate("ABCDEFGHIJKLMNOPQRSTUVWX")}
    bits |= {c: data >> (15 - n) & 1 for n, c in enumerate("abcdefghijklmnop")}
    order = "ijklmnopIJKLMNOPABCDEFGHdefghabcQRSTUVWX"
    return "".join(LETTERS[int("".join(str(bits[c]) for c in order[n: n + 5]), 2)] for n in range(0, 40, 5))


def presses(device, address, data):
    out = []
    if device == "genie":
        code = genie(address, data)
        print("code", code[:4] + "-" + code[4:])
        row, col = 0, 1
        for c in code:
            r = next(n for n, line in enumerate(ROWS) if c in line)
            k = ROWS[r].index(c)
            # the ends of the middle row are reached along it
            out += ["Down"] * (r - row) + ["Up"] * (row - r) if r == 1 else []
            out += ["Right"] * (k - col) + ["Left"] * (col - k)
            out += ["Down"] * (r - row) + ["Up"] * (row - r) if r != 1 else []
            out.append("A")
            row, col = r, k
    else:
        for n, digit in enumerate(f"{address:06X}{data:04X}"):
            out += ["Up"] * int(digit, 16) + (["Right"] if n < 9 else [])
    return out + ["Start"]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("device", choices=["genie", "replay"])
    ap.add_argument("game")
    ap.add_argument("address", type=lambda v: int(v, 16))
    ap.add_argument("data", type=lambda v: int(v, 16))
    for name in ("system", "core", "rcdd", "out"):
        ap.add_argument("--" + name, required=True)
    ap.add_argument("--frames", type=int, default=610, help="frames to run after the last press (the Game Genie takes about 300 to leave)")
    a = ap.parse_args()
    program = os.path.join(a.system, {"genie": "ggenie.bin", "replay": "areplay.bin"}[a.device])
    actions, script, at = [], [], 380
    PERIOD, HOLD = (30, 10) if a.device == "genie" else (14, 5)  # the Game Genie looks at the pad less often
    for key in presses(a.device, a.address, a.data):
        actions += ["--at", f"{at}:key_down=Joy1{key}", "--at", f"{at + HOLD}:key_up=Joy1{key}"]
        # the core's pad: Y is A, B is B, A is C
        script += [f"{at} {'y' if key == 'A' else key.lower()}", f"{at + HOLD} -"]
        at += PERIOD
    pictures = [os.path.join(a.out, f"{a.device}-{n}.png") for n in ("menu", "ours", "reference")]
    end = str(at + a.frames)
    subprocess.run([os.path.abspath(a.rcdd), "sega-genesis", "--headless", "--frames", end, "--rom", a.game, "--cheat-cart", program,
                    "--at", f"{at - PERIOD - 1}:screenshot={pictures[0]}", "--dump-screen", pictures[1], *actions],
                   check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    inputs = os.path.join(a.out, "input.txt")
    with open(inputs, "w") as f:
        f.write("\n".join(script) + "\n")
    lock = "game genie" if a.device == "genie" else "action replay (pro)"
    subprocess.run([sys.executable, os.path.join(HERE, "../../../rctools/scripts/libretro_run.py"), a.core, a.game, "--frames", end,
                    "--system-dir", a.system, "--option", f"genesis_plus_gx_lock_on={lock}", "--input", inputs, "--out-frame",
                    pictures[2]], check=True, stdout=subprocess.DEVNULL)
    print(*pictures)


main()
