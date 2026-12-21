#!/usr/bin/env python3
"""Join PNG frames (same size) into one animated PNG without decoding them: each frame's IDAT data is reused.

usage: python3 -I docs/assets/tools/frames_to_apng.py <delay-ms> <out.png> <frame.png>...
A frame identical to the one before it is dropped. The last frame is held for 4 s, the animation loops.
"""
import struct
import sys
import zlib


def chunks(data):
    pos = 8
    while pos < len(data):
        n, kind = struct.unpack(">I4s", data[pos:pos + 8])
        yield kind, data[pos + 8:pos + 8 + n]
        pos += 12 + n


def chunk(kind, body):
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))


def main(delay, out, frames):
    unique = [frames[0]]
    for path in frames[1:]:
        if open(path, "rb").read() != open(unique[-1], "rb").read():
            unique.append(path)
    frames = unique
    first = open(frames[0], "rb").read()
    ihdr = next(b for k, b in chunks(first) if k == b"IHDR")
    w, h = struct.unpack(">II", ihdr[:8])
    parts = [first[:8], chunk(b"IHDR", ihdr), chunk(b"acTL", struct.pack(">II", len(frames), 0))]
    seq = 0
    for i, path in enumerate(frames):
        data = open(path, "rb").read()
        if next(b for k, b in chunks(data) if k == b"IHDR") != ihdr:
            sys.exit(f"{path}: not the same size and format as the first frame")
        ms = 4000 if i == len(frames) - 1 else delay
        parts.append(chunk(b"fcTL", struct.pack(">IIIIIHHBB", seq, w, h, 0, 0, ms, 1000, 0, 0)))
        seq += 1
        idat = b"".join(b for k, b in chunks(data) if k == b"IDAT")
        if i == 0:
            parts.append(chunk(b"IDAT", idat))
        else:
            parts.append(chunk(b"fdAT", struct.pack(">I", seq) + idat))
            seq += 1
    parts.append(chunk(b"IEND", b""))
    open(out, "wb").write(b"".join(parts))


if __name__ == "__main__":
    if len(sys.argv) < 4:
        sys.exit(__doc__)
    main(int(sys.argv[1]), sys.argv[2], sys.argv[3:])
