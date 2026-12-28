#!/usr/bin/env python3
"""Sweep the pointer across a vertical range on $DISPLAY through XTest.

Only affects the display named by $DISPLAY, so it is safe to point at a nested
Xephyr server. Usage:
  hover.py X Y0 Y1 STEP DELAY SECONDS
Moves between Y0 and Y1 in STEP increments every DELAY seconds, cycling back
and forth, for SECONDS. With rows 28px high, STEP 28 and DELAY 0.01 crosses
about 100 row boundaries per second.
"""
import ctypes
import sys
import time

X11 = ctypes.CDLL("libX11.so.6")
Xtst = ctypes.CDLL("libXtst.so.6")
X11.XOpenDisplay.restype = ctypes.c_void_p
X11.XOpenDisplay.argtypes = [ctypes.c_char_p]
X11.XSync.argtypes = [ctypes.c_void_p, ctypes.c_int]
Xtst.XTestFakeMotionEvent.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_ulong]

x, y0, y1, step, delay, seconds = (
    int(sys.argv[1]),
    int(sys.argv[2]),
    int(sys.argv[3]),
    int(sys.argv[4]),
    float(sys.argv[5]),
    float(sys.argv[6]),
)
display = X11.XOpenDisplay(None)
if not display:
    raise SystemExit("no display")

ys = list(range(y0, y1 + 1, step))
if len(ys) < 2:
    raise SystemExit("range must hold at least two positions")
start = time.time()
i = 0
while time.time() - start < seconds:
    cycle = i % (2 * len(ys) - 2)
    y = ys[cycle if cycle < len(ys) else 2 * len(ys) - 2 - cycle]
    Xtst.XTestFakeMotionEvent(display, -1, x, y, 0)
    X11.XSync(display, 0)
    i += 1
    if delay > 0:
        time.sleep(delay)
