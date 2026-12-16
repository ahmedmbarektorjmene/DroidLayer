#!/usr/bin/env python3
import os, socket, sys
base = sys.argv[1]
out = sys.argv[2]
os.makedirs(base, exist_ok=True)
for n in ("logdw", "logd"):
    try: os.unlink(os.path.join(base, n))
    except FileNotFoundError: pass
p = os.path.join(base, "logdw")
s = socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM)
s.bind(p)
os.chmod(p, 0o666)
f = open(out, "a", buffering=1)
f.write("READY logdw dgram\n")
while True:
    d = s.recv(65536)
    txt = "".join(chr(c) if 32 <= c < 127 else ("\n" if c == 10 else ".") for c in d)
    f.write(txt + "\n")
