#!/usr/bin/env python3
"""Send synthetic input to an X display through XTest.

Only affects the display named by $DISPLAY, so it is safe to point at a nested
Xephyr server. Commands:
  move X Y | click [BUTTON] | key COMBO | sleep SECONDS | type TEXT
COMBO is a "+"-joined list such as "ctrl+f" or "alt+Left".
"""
import ctypes
import sys
import time

X11 = ctypes.CDLL("libX11.so.6")
Xtst = ctypes.CDLL("libXtst.so.6")
X11.XOpenDisplay.restype = ctypes.c_void_p
X11.XOpenDisplay.argtypes = [ctypes.c_char_p]
X11.XStringToKeysym.restype = ctypes.c_ulong
X11.XStringToKeysym.argtypes = [ctypes.c_char_p]
X11.XKeysymToKeycode.restype = ctypes.c_uint
X11.XKeysymToKeycode.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
X11.XFlush.argtypes = [ctypes.c_void_p]
X11.XSync.argtypes = [ctypes.c_void_p, ctypes.c_int]
Xtst.XTestFakeKeyEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
Xtst.XTestFakeButtonEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
Xtst.XTestFakeMotionEvent.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_ulong]

MODIFIERS = {
    "ctrl": "Control_L",
    "control": "Control_L",
    "alt": "Alt_L",
    "shift": "Shift_L",
    "super": "Super_L",
}

display = X11.XOpenDisplay(None)
if not display:
    raise SystemExit("no display")


def keycode(name):
    sym = X11.XStringToKeysym(name.encode())
    if not sym:
        raise SystemExit(f"unknown keysym: {name}")
    return X11.XKeysymToKeycode(display, sym)


def key(combo):
    parts = combo.split("+")
    mods = [MODIFIERS.get(p.lower(), p) for p in parts[:-1]]
    for mod in mods:
        Xtst.XTestFakeKeyEvent(display, keycode(mod), 1, 0)
    code = keycode(parts[-1])
    Xtst.XTestFakeKeyEvent(display, code, 1, 0)
    Xtst.XTestFakeKeyEvent(display, code, 0, 0)
    for mod in reversed(mods):
        Xtst.XTestFakeKeyEvent(display, keycode(mod), 0, 0)
    X11.XSync(display, 0)


def move(x, y):
    Xtst.XTestFakeMotionEvent(display, -1, x, y, 0)
    X11.XSync(display, 0)


def click(button=1):
    Xtst.XTestFakeButtonEvent(display, button, 1, 0)
    Xtst.XTestFakeButtonEvent(display, button, 0, 0)
    X11.XSync(display, 0)


def type_text(text):
    for ch in text:
        name = "space" if ch == " " else ch
        key(name)


def main():
    args = sys.argv[1:]
    i = 0
    while i < len(args):
        cmd = args[i]
        if cmd == "key":
            key(args[i + 1])
            i += 2
        elif cmd == "move":
            move(int(args[i + 1]), int(args[i + 2]))
            i += 3
        elif cmd == "click":
            if i + 1 < len(args) and args[i + 1].isdigit():
                click(int(args[i + 1]))
                i += 2
            else:
                click(1)
                i += 1
        elif cmd == "type":
            type_text(args[i + 1])
            i += 2
        elif cmd == "sleep":
            time.sleep(float(args[i + 1]))
            i += 2
        else:
            raise SystemExit(f"unknown command: {cmd}")


if __name__ == "__main__":
    main()
