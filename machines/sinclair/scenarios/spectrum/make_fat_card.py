"""Makes a 32 MB card or drive image with one FAT16 partition: make_fat_card.py OUT.img [NAME.EXT=FILE ...]"""
import struct
import sys

SECTORS = 65536
START = 63
PER_CLUSTER = 4
ROOT_ENTRIES = 512


def main():
    out, *files = sys.argv[1:]
    size = SECTORS - START
    fat_sectors = (size // PER_CLUSTER * 2 + 511) // 512
    boot = bytearray(512)
    boot[0:11] = b"\xeb\x3c\x90MSDOS5.0"
    struct.pack_into("<HBHBHHBHHHII", boot, 11, 512, PER_CLUSTER, 1, 2, ROOT_ENTRIES, 0, 0xF8, fat_sectors, 63, 16, START, size)
    boot[36:62] = b"\x80\x00\x29" + b"RCRC" + b"TESTCARD   " + b"FAT16   "
    boot[510:] = b"\x55\xaa"
    fat = bytearray(fat_sectors * 512)
    struct.pack_into("<HH", fat, 0, 0xFFF8, 0xFFFF)
    root = bytearray(ROOT_ENTRIES * 32)
    root[0:12] = b"TESTCARD   \x08"
    data = bytearray()
    cluster = 2
    for number, item in enumerate(files, 1):
        name, path = item.split("=", 1)
        content = open(path, "rb").read()
        stem, _, extension = name.upper().partition(".")
        count = max(1, -(-len(content) // (PER_CLUSTER * 512)))
        entry = f"{stem:<8.8}{extension:<3.3}".encode() + b"\x20" + bytes(14)
        entry += struct.pack("<HI", cluster, len(content))
        root[number * 32 : number * 32 + 32] = entry
        for i in range(count):
            following = 0xFFFF if i == count - 1 else cluster + i + 1
            struct.pack_into("<H", fat, (cluster + i) * 2, following)
        data += content.ljust(count * PER_CLUSTER * 512, b"\0")
        cluster += count
    mbr = bytearray(512)
    mbr[446:462] = struct.pack("<B3sB3sII", 0x80, b"\x01\x01\x00", 6, b"\x0f\x3f\x40", START, size)
    mbr[510:] = b"\x55\xaa"
    image = mbr + bytes((START - 1) * 512) + boot + fat + fat + root + data
    with open(out, "wb") as f:
        f.write(image.ljust(SECTORS * 512, b"\0"))


main()
