"""Finishes an enginehook.exe that was linked for x86_64-pc-windows-gnu.

    python3 tools/gnu-finish.py <built.exe> <finished.exe>

The GNU linker leaves three things that Windows' loader or the game do not take:
the alignment word of the TLS directory, relocations of offsets into the TLS
section, and the header's system version (6.0 here). Not needed for a build with
MSVC.
"""
import struct
import sys


def main(source, target):
    b = bytearray(open(source, "rb").read())
    pe = struct.unpack_from("<I", b, 60)[0]
    opt = pe + 24
    count = struct.unpack_from("<H", b, pe + 6)[0]
    table = opt + struct.unpack_from("<H", b, pe + 20)[0]
    sections = [struct.unpack_from("<8sIIII", b, table + 40 * i) for i in range(count)]

    def offset(rva):
        for _, virtual, at, raw, place in sections:
            if at <= rva < at + max(virtual, raw):
                return rva - at + place
        raise ValueError(hex(rva))

    tls = struct.unpack_from("<I", b, opt + 112 + 72)[0]
    if tls:
        struct.pack_into("<I", b, offset(tls) + 36, 0x00700000)
    size_of_tls = next((s[1] for s in sections if s[0].startswith(b".tls")), 0)
    rva, size = struct.unpack_from("<II", b, opt + 112 + 40)
    o = offset(rva)
    end = o + size
    while o < end:
        page, block = struct.unpack_from("<II", b, o)
        for q in range(o + 8, o + block, 2):
            word = struct.unpack_from("<H", b, q)[0]
            if word >> 12 != 3:
                continue
            value = struct.unpack_from("<I", b, offset(page + (word & 4095)))[0]
            if value > size_of_tls:
                raise ValueError("a 32-bit relocation that is no TLS offset")
            struct.pack_into("<H", b, q, 0)
        o += block
    struct.pack_into("<HH", b, opt + 40, 6, 0)
    struct.pack_into("<HH", b, opt + 48, 6, 0)
    struct.pack_into("<I", b, opt + 64, 0)
    open(target, "wb").write(b)


if __name__ == "__main__":
    main(*sys.argv[1:3])
