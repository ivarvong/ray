"""Writes patches.png: sixteen colours from the steps of `look::color::Uplift`, so
that a picture's spectra are exactly those of `rgb`. 16-bit, 128 by 96.
usage: python patches.py [folder]"""
import struct, sys, zlib
import numpy as np
STEPS = [(14, 13, 11), (12, 4, 3), (4, 8, 13), (13, 10, 3), (3, 3, 4), (5, 10, 5), (12, 12, 13), (9, 5, 10),
         (6, 12, 12), (13, 8, 8), (8, 7, 5), (2, 5, 10), (10, 11, 4), (7, 3, 3), (4, 6, 5), (11, 9, 12)]
if __name__ == "__main__":
    c = (np.array(STEPS) / 16.0) ** 2
    s = np.where(c <= 0.0031308, 12.92 * c, 1.055 * c ** (1 / 2.4) - 0.055)
    img = np.round(s * 65535).astype(">u2").reshape(4, 4, 3).repeat(24, 0).repeat(32, 1)
    chunk = lambda k, d: struct.pack(">I", len(d)) + k + d + struct.pack(">I", zlib.crc32(k + d))
    raw = b"".join(b"\0" + row.tobytes() for row in img)
    open((sys.argv[1] if len(sys.argv) > 1 else ".") + "/patches.png", "wb").write(
        b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 128, 96, 16, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))
