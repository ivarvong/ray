#!/usr/bin/env python3
"""Writes steps.wasm and stripe.wasm, by hand, since they are that small.
steps:  how rough a place is: `left` where x < 0 and `right` elsewhere.
stripe: a lamp that shines `bright` where |x| < `half` and not at all elsewhere."""
import os, struct
def u(n):
    out = b""
    while True:
        b = n & 127; n >>= 7
        out += bytes([b | (128 if n else 0)])
        if not n: return out
name = lambda s: u(len(s)) + s.encode()
sec = lambda i, body: bytes([i]) + u(len(body)) + body
vec = lambda xs: u(len(xs)) + b"".join(xs)
F = b"\x7d"; I = b"\x7f"
def module(types, imports, export, code, params):
    m = b"\0asm\1\0\0\0" + sec(1, vec([b"\x60" + vec(a) + vec(r) for a, r in types]))
    m += sec(2, vec([name("render") + name(n) + b"\0" + u(t) for n, t in imports])) + sec(3, vec([u(0)]))
    m += sec(7, vec([name(export) + b"\0" + u(len(imports))]))
    body = u(0) + code + b"\x0b"
    return m + sec(10, vec([u(len(body)) + body])) + sec(0, name("render.params") + params.encode())
const = lambda x: b"\x43" + struct.pack("<f", x)
i32 = lambda n: b"\x41" + u(n)       # below 64
call = lambda f: b"\x10" + u(f)
types = [([], []), ([], [F]), ([I], [F]), ([F], []), ([I, F], [])]
# select(a, b, c) leaves a where c is true.
steps = i32(0) + call(1) + i32(1) + call(1) + call(0) + const(0.0) + b"\x5d" + b"\x1b" + call(2)
stripe = b"".join(i32(k) + i32(1) + call(1) + const(0.0) + call(0) + b"\x8b" + i32(0) + call(1) + b"\x5d" + b"\x1b" + call(2) for k in range(4))
here = os.path.dirname(os.path.abspath(__file__))
for file, m in [("steps", module(types, [("place_x", 1), ("param", 2), ("number", 3)], "number", steps, "left number 0.2 from 0.001 to 1\nright number 0.2 from 0.001 to 1\n")),
                ("stripe", module(types, [("place_x", 1), ("param", 2), ("shine", 4)], "glow", stripe, "half number 0.005 from 0 to 100\nbright number 1 from 0 to 1000\n"))]:
    open(os.path.join(here, file + ".wasm"), "wb").write(m)
