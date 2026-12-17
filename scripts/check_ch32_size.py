#!/usr/bin/env python3
"""Check that the CH32V203 firmware image fits its flash code region.

Usage: scripts/check_ch32_size.py <elf> [limit_bytes]

The linker script places .vector_table, .text, .rodata and .data in the
123392-byte code region (128 KiB flash minus the 7.5 KiB credential store).
The CH32V203 has almost no headroom, so CI enforces the budget explicitly.
"""

import struct
import sys

SECTIONS = (".vector_table", ".text", ".rodata", ".data")
DEFAULT_LIMIT = 123392


def main() -> int:
    if len(sys.argv) < 2:
        print(__doc__.strip(), file=sys.stderr)
        return 2
    path = sys.argv[1]
    limit = int(sys.argv[2]) if len(sys.argv) > 2 else DEFAULT_LIMIT
    data = open(path, "rb").read()
    shoff = struct.unpack_from("<I", data, 32)[0]
    shentsize = struct.unpack_from("<H", data, 46)[0]
    shnum = struct.unpack_from("<H", data, 48)[0]
    shstrndx = struct.unpack_from("<H", data, 50)[0]
    shstr_off = struct.unpack_from("<I", data, shoff + shstrndx * shentsize + 16)[0]

    def name_at(off: int) -> str:
        end = data.index(b"\0", shstr_off + off)
        return data[shstr_off + off : end].decode()

    sizes = {}
    total = 0
    for i in range(shnum):
        base = shoff + i * shentsize
        name_off, _typ, _flags, _addr, _off, size = struct.unpack_from("<IIIIII", data, base)
        name = name_at(name_off)
        if name in SECTIONS:
            sizes[name] = size
            total += size

    for name in SECTIONS:
        if name in sizes:
            print(f"{name:15} {sizes[name]:6}")
    spare = limit - total
    print(f"{'total':15} {total:6} / {limit} ({spare:+d} bytes spare)")
    return 0 if total <= limit else 1


if __name__ == "__main__":
    sys.exit(main())
