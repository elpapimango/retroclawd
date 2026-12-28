"""Types one country's characters and compares the bytes GEMDOS read (see run.sh)."""
import pathlib
import re
import shutil
import subprocess
import sys

rcdd, country, keymap, out = sys.argv[1:]
rcdd = shutil.which(rcdd) or rcdd  # Windows: finds the .exe
ascii_text = "".join(chr(c) for c in range(32, 127))
# what each ROM's tables hold (the Swedish one has no section sign, the German one no degree sign)
own = {"se": "åäöÅÄÖéÉüÜ", "de": "äöüÄÖÜß§", "fr": "éèàçù§°£âêîôûëïü¨"}[country]
text = ascii_text + own
# the ST's codes for the national letters (unicode.org ATARIST.TXT)
atari = {"å": 0x86, "ä": 0x84, "ö": 0x94, "Å": 0x8F, "Ä": 0x8E, "Ö": 0x99, "é": 0x82, "É": 0x90, "§": 0xDD, "ü": 0x81, "Ü": 0x9A,
         "ß": 0x9E, "°": 0xF8, "è": 0x8A, "à": 0x85, "ç": 0x87, "ù": 0x97, "£": 0x9C, "â": 0x83, "ê": 0x88, "î": 0x8C,
         "ô": 0x93, "û": 0x96, "ë": 0x89, "ï": 0x8B, "¨": 0xB9}
want = bytes(atari.get(c, ord(c) if c.isascii() else 0) for c in text)
# --type folds capitals to the plain key unless told not to
config = pathlib.Path(out, "exact.toml")
config.write_text('[input]\npaste_case = "exact"\n', encoding="utf-8")
# one key down and up every 6 frames or so; `\` is escaped for --type
frames = 600 + 20 * len(text)
run = subprocess.run(
    [rcdd, "atari-st", "--headless", "--firmware", "auto", "--keymap", keymap, "--program", f"{out}/echo.prg",
     "--config", str(config), "--type", text.replace("\\", "\\\\"), "--type-after", "500", "--frames", str(frames),
     "--dump-memory", f"main@$60000:{len(want) + 4}"],
    capture_output=True, text=True, encoding="utf-8", errors="replace")
if run.returncode != 0:
    sys.exit(f"{country}: {run.stderr.strip()}")
# the dump is hex lines of "address: bytes"
got = bytes.fromhex("".join(re.findall(r"^\s*0x[0-9A-F]+:((?: [0-9A-F]{2})+)", run.stdout, re.M)))
if got[: len(want)] == want:
    print(f"{country} ok")
else:
    print(f"{country} MISMATCH\n want {want!r}\n got  {got!r}")
    sys.exit(1)
