#!/usr/bin/env python3
"""Headless GUI regression test for the file manager, meant to run in CI under Xvfb."""
import ctypes
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

from PIL import Image, ImageChops

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "dist" / "file-manager-linux-x86_64"
ART = ROOT / "gui-artifacts"

SIDEBAR_W = 240
TITLEBAR_H = 40
ADDRESSBAR_H = 48
STATUSBAR_H = 28
SCROLLBAR_GUTTER = 14
ICON_SIZE = 96
CELL_W = 120
CELL_H = 148
CAPTION_W = 46
TAB_PANEL_W = 360
TAB_PANEL_ROW_H = 44


class XTest:
    def __init__(self):
        self.x11 = ctypes.CDLL("libX11.so.6")
        self.xtst = ctypes.CDLL("libXtst.so.6")
        self.x11.XInitThreads()
        self.x11.XOpenDisplay.restype = ctypes.c_void_p
        self.x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
        self.x11.XStringToKeysym.restype = ctypes.c_ulong
        self.x11.XStringToKeysym.argtypes = [ctypes.c_char_p]
        self.x11.XKeysymToKeycode.restype = ctypes.c_uint
        self.x11.XKeysymToKeycode.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
        self.x11.XFlush.argtypes = [ctypes.c_void_p]
        self.x11.XSync.argtypes = [ctypes.c_void_p, ctypes.c_int]
        self.xtst.XTestFakeKeyEvent.argtypes = [
            ctypes.c_void_p,
            ctypes.c_uint,
            ctypes.c_int,
            ctypes.c_ulong,
        ]
        self.xtst.XTestFakeButtonEvent.argtypes = [
            ctypes.c_void_p,
            ctypes.c_uint,
            ctypes.c_int,
            ctypes.c_ulong,
        ]
        self.xtst.XTestFakeMotionEvent.argtypes = [
            ctypes.c_void_p,
            ctypes.c_int,
            ctypes.c_int,
            ctypes.c_int,
            ctypes.c_ulong,
        ]
        self.display = self.x11.XOpenDisplay(None)
        if not self.display:
            raise RuntimeError("cannot open X display")

    def keycode(self, name):
        sym = self.x11.XStringToKeysym(name.encode())
        if not sym:
            raise RuntimeError(f"unknown keysym {name}")
        return self.x11.XKeysymToKeycode(self.display, sym)

    def sync(self):
        self.x11.XSync(self.display, 0)

    def move(self, x, y):
        self.xtst.XTestFakeMotionEvent(self.display, -1, int(x), int(y), 0)
        self.sync()

    def button(self, button, down):
        self.xtst.XTestFakeButtonEvent(self.display, button, 1 if down else 0, 0)
        self.sync()

    def click(self, x, y, button=1, hold=0.04):
        self.move(x, y)
        time.sleep(0.05)
        self.button(button, True)
        time.sleep(hold)
        self.button(button, False)
        time.sleep(0.05)

    def wheel(self, x, y, down=True, times=1):
        self.move(x, y)
        time.sleep(0.08)
        button = 5 if down else 4
        for _ in range(times):
            self.button(button, True)
            self.button(button, False)
            time.sleep(0.08)

    def drag(self, points, hold_after=0.0, step_delay=0.02):
        start = points[0]
        self.move(*start)
        time.sleep(0.08)
        self.button(1, True)
        time.sleep(0.08)
        for point in points[1:]:
            self.move(*point)
            time.sleep(step_delay)
        if hold_after > 0:
            time.sleep(hold_after)
        self.button(1, False)
        time.sleep(0.08)


class XdndTarget:
    """Minimal XDND drop target used to verify outbound file drags."""

    def __init__(self, x, y, width=200, height=200):
        self.x = x
        self.y = y
        self.width = width
        self.height = height
        self.received = None
        self.error = None
        self.ready = threading.Event()
        self.done = threading.Event()
        self.thread = threading.Thread(target=self._run, daemon=True)

    def start(self):
        self.thread.start()
        if not self.ready.wait(5):
            raise RuntimeError("XDND target did not become ready")
        time.sleep(0.25)

    def wait(self, timeout=6.0):
        if not self.done.wait(timeout):
            raise AssertionError(f"XDND target timed out: {self.error}")
        if self.error:
            raise AssertionError(self.error)
        return self.received

    def close(self):
        self.thread.join(timeout=2)

    def _run(self):
        x11 = ctypes.CDLL("libX11.so.6")
        x11.XInitThreads()
        x11.XOpenDisplay.restype = ctypes.c_void_p
        x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
        x11.XDefaultRootWindow.restype = ctypes.c_ulong
        x11.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
        x11.XCreateSimpleWindow.restype = ctypes.c_ulong
        x11.XCreateSimpleWindow.argtypes = [
            ctypes.c_void_p,
            ctypes.c_ulong,
            ctypes.c_int,
            ctypes.c_int,
            ctypes.c_uint,
            ctypes.c_uint,
            ctypes.c_uint,
            ctypes.c_ulong,
            ctypes.c_ulong,
        ]
        x11.XSelectInput.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_long]
        x11.XMapWindow.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
        x11.XRaiseWindow.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
        x11.XFlush.argtypes = [ctypes.c_void_p]
        x11.XSync.argtypes = [ctypes.c_void_p, ctypes.c_int]
        x11.XInternAtom.restype = ctypes.c_ulong
        x11.XInternAtom.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int]
        x11.XChangeProperty.argtypes = [
            ctypes.c_void_p,
            ctypes.c_ulong,
            ctypes.c_ulong,
            ctypes.c_ulong,
            ctypes.c_int,
            ctypes.c_int,
            ctypes.c_void_p,
            ctypes.c_int,
        ]
        x11.XSendEvent.argtypes = [
            ctypes.c_void_p,
            ctypes.c_ulong,
            ctypes.c_int,
            ctypes.c_long,
            ctypes.c_void_p,
        ]
        x11.XPending.argtypes = [ctypes.c_void_p]
        x11.XNextEvent.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
        x11.XConvertSelection.argtypes = [
            ctypes.c_void_p,
            ctypes.c_ulong,
            ctypes.c_ulong,
            ctypes.c_ulong,
            ctypes.c_ulong,
            ctypes.c_ulong,
        ]
        x11.XGetWindowProperty.argtypes = [
            ctypes.c_void_p,
            ctypes.c_ulong,
            ctypes.c_ulong,
            ctypes.c_long,
            ctypes.c_long,
            ctypes.c_int,
            ctypes.c_ulong,
            ctypes.POINTER(ctypes.c_ulong),
            ctypes.POINTER(ctypes.c_int),
            ctypes.POINTER(ctypes.c_ulong),
            ctypes.POINTER(ctypes.c_ulong),
            ctypes.POINTER(ctypes.c_void_p),
        ]
        x11.XFree.argtypes = [ctypes.c_void_p]
        x11.XDestroyWindow.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
        x11.XCloseDisplay.argtypes = [ctypes.c_void_p]

        display = None
        window = None
        try:
            display = x11.XOpenDisplay(None)
            if not display:
                raise RuntimeError("XDND target cannot open display")
            root = x11.XDefaultRootWindow(display)
            window = x11.XCreateSimpleWindow(
                display, root, self.x, self.y, self.width, self.height, 0, 0, 0xFFFFFF
            )
            x11.XSelectInput(display, window, (1 << 22) | (1 << 17))
            atom_atom = x11.XInternAtom(display, b"ATOM", 0)
            xdnd_aware = x11.XInternAtom(display, b"XdndAware", 0)
            xdnd_enter = x11.XInternAtom(display, b"XdndEnter", 0)
            xdnd_position = x11.XInternAtom(display, b"XdndPosition", 0)
            xdnd_status = x11.XInternAtom(display, b"XdndStatus", 0)
            xdnd_drop = x11.XInternAtom(display, b"XdndDrop", 0)
            xdnd_finished = x11.XInternAtom(display, b"XdndFinished", 0)
            xdnd_selection = x11.XInternAtom(display, b"XdndSelection", 0)
            xdnd_action_copy = x11.XInternAtom(display, b"XdndActionCopy", 0)
            text_uri_list = x11.XInternAtom(display, b"text/uri-list", 0)
            prop = x11.XInternAtom(display, b"XDND_TEST_DATA", 0)
            version = ctypes.c_ulong(5)
            x11.XChangeProperty(
                display,
                window,
                xdnd_aware,
                atom_atom,
                32,
                0,
                ctypes.byref(version),
                1,
            )
            x11.XMapWindow(display, window)
            x11.XRaiseWindow(display, window)
            x11.XSync(display, 0)
            self.ready.set()
            deadline = time.time() + 20.0
            drop_source = None
            while time.time() < deadline:
                while x11.XPending(display):
                    event = (ctypes.c_long * 24)()
                    x11.XNextEvent(display, ctypes.byref(event))
                    event_type = event[0] & 0xFF
                    if event_type == 33:
                        message_type = event[5] & 0xFFFFFFFF
                        data = [event[7 + i] & 0xFFFFFFFF for i in range(5)]
                        source = data[0]
                        if message_type == xdnd_enter:
                            continue
                        if message_type == xdnd_position:
                            reply = (ctypes.c_long * 24)()
                            reply[0] = 33
                            reply[4] = source
                            reply[5] = xdnd_status
                            reply[6] = 32
                            reply[7] = window
                            reply[8] = 1
                            reply[9] = 0
                            reply[10] = 0
                            reply[11] = xdnd_action_copy
                            x11.XSendEvent(display, source, 0, 0, ctypes.byref(reply))
                            x11.XFlush(display)
                        elif message_type == xdnd_drop:
                            drop_source = source
                            x11.XConvertSelection(
                                display, xdnd_selection, text_uri_list, prop, window, 0
                            )
                            x11.XFlush(display)
                    elif event_type == 31:
                        if drop_source is None:
                            continue
                        actual_type = ctypes.c_ulong()
                        actual_format = ctypes.c_int()
                        nitems = ctypes.c_ulong()
                        bytes_after = ctypes.c_ulong()
                        prop_ptr = ctypes.c_void_p()
                        status = x11.XGetWindowProperty(
                            display,
                            window,
                            prop,
                            0,
                            4096,
                            0,
                            0,
                            ctypes.byref(actual_type),
                            ctypes.byref(actual_format),
                            ctypes.byref(nitems),
                            ctypes.byref(bytes_after),
                            ctypes.byref(prop_ptr),
                        )
                        raw = b""
                        if status == 0 and prop_ptr.value:
                            size = nitems.value * (actual_format.value // 8)
                            raw = ctypes.string_at(prop_ptr, size)
                            x11.XFree(prop_ptr)
                        text = raw.decode("utf-8", errors="replace").strip("\x00")
                        self.received = [
                            line for line in text.splitlines() if line and not line.startswith("#")
                        ]
                        reply = (ctypes.c_long * 24)()
                        reply[0] = 33
                        reply[4] = drop_source
                        reply[5] = xdnd_finished
                        reply[6] = 32
                        reply[7] = window
                        reply[8] = 1
                        reply[9] = xdnd_action_copy
                        reply[10] = 0
                        reply[11] = 0
                        x11.XSendEvent(display, drop_source, 0, 0, ctypes.byref(reply))
                        x11.XFlush(display)
                        self.done.set()
                        return
                time.sleep(0.01)
            if not self.done.is_set():
                self.error = "XDND target did not receive a drop"
                self.done.set()
        except Exception as error:
            self.error = f"XDND target failed: {error}"
            self.done.set()
        finally:
            if window and display:
                x11.XDestroyWindow(display, window)
            if display:
                x11.XCloseDisplay(display)


def run(cmd, **kwargs):
    return subprocess.run(cmd, capture_output=True, text=True, **kwargs)

GTK_DROP_SCRIPT = r"""
import sys
import gi
gi.require_version("Gtk", "3.0")
from gi.repository import Gtk, Gdk, GLib

result_path = sys.argv[1]
window = Gtk.Window(title="XDND GTK Target")
window.set_default_size(200, 200)
window.move(1000, 300)
window.drag_dest_set(
    Gtk.DestDefaults.ALL,
    [Gtk.TargetEntry.new("text/uri-list", 0, 0)],
    Gdk.DragAction.COPY,
)

def on_received(_widget, context, _x, _y, selection, _info, time):
    uris = selection.get_uris() or []
    with open(result_path, "w", encoding="utf-8") as output:
        output.write("\n".join(uris))
    Gtk.drag_finish(context, True, False, time)
    GLib.timeout_add(100, Gtk.main_quit)

window.connect("drag-data-received", on_received)
window.connect("destroy", Gtk.main_quit)
window.show_all()
window.present()
with open(result_path + ".ready", "w", encoding="utf-8") as output:
    output.write("1")
Gtk.main()
"""


class GtkDropTarget:
    """Real GTK3 drag destination, similar to LocalSend and browser drop zones."""

    def __init__(self, width=200, height=200):
        self.x = 1000
        self.y = 300
        self.width = width
        self.height = height
        self.dir = tempfile.mkdtemp(prefix="fm-gtk-dnd-")
        self.result_path = Path(self.dir) / "uris.txt"
        self.proc = None

    def start(self):
        self.proc = subprocess.Popen(
            [sys.executable, "-c", GTK_DROP_SCRIPT, str(self.result_path)],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            text=True,
        )
        deadline = time.time() + 8.0
        ready = Path(str(self.result_path) + ".ready")
        while time.time() < deadline:
            if ready.exists():
                time.sleep(0.35)
                return
            if self.proc.poll() is not None:
                stderr = self.proc.stderr.read() if self.proc.stderr else ""
                raise RuntimeError(f"GTK drop target exited early: {stderr}")
            time.sleep(0.05)
        raise RuntimeError("GTK drop target did not become ready")

    def wait(self, timeout=8.0):
        deadline = time.time() + timeout
        while time.time() < deadline:
            if self.result_path.exists():
                content = self.result_path.read_text(encoding="utf-8").strip()
                if content:
                    return content.splitlines()
            if self.proc.poll() is not None:
                stderr = self.proc.stderr.read() if self.proc.stderr else ""
                raise AssertionError(f"GTK drop target exited without data: {stderr}")
            time.sleep(0.05)
        raise AssertionError("GTK drop target timed out without receiving a drop")

    def close(self):
        if self.proc is not None and self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=2)
            except subprocess.TimeoutExpired:
                self.proc.kill()
        shutil.rmtree(self.dir, ignore_errors=True)



PORTAL_CALL_SCRIPT = r"""
import json
import sys
import gi
gi.require_version("GLib", "2.0")
from gi.repository import Gio, GLib

result_path, method, handle, app_id, title, current_folder, current_name, mode = sys.argv[1:9]
options = {}
if mode == "open-multi":
    options["multiple"] = GLib.Variant("b", True)
if mode == "open-dir":
    options["directory"] = GLib.Variant("b", True)
if method == "OpenFile":
    options["accept_label"] = GLib.Variant("s", "Abrir")
if current_folder:
    options["current_folder"] = GLib.Variant("ay", current_folder.encode("utf-8") + b"\0")
if current_name:
    options["current_name"] = GLib.Variant("s", current_name)
if mode == "save-multi":
    options["files"] = GLib.Variant("aay", [b"uno.txt\0", b"dos.txt\0"])
try:
    connection = Gio.bus_get_sync(Gio.BusType.SESSION, None)
    params = GLib.Variant("(osssa{sv})", (handle, app_id, "", title, options))
    reply = connection.call_sync(
        "org.freedesktop.impl.portal.desktop.filemanager",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.impl.portal.FileChooser",
        method,
        params,
        GLib.VariantType.new("(ua{sv})"),
        Gio.DBusCallFlags.NONE,
        20000,
        None,
    )
    response, results = reply.unpack()
    uris = results.get("uris", []) if isinstance(results, dict) else []
    payload = {"response": int(response), "uris": list(uris)}
except Exception as error:
    payload = {"error": str(error)}
with open(result_path, "w", encoding="utf-8") as output:
    json.dump(payload, output)
"""


class PortalCall:
    """Calls our xdg-desktop-portal FileChooser backend directly and collects its reply."""

    def __init__(
        self,
        env,
        method,
        handle,
        app_id,
        title,
        current_folder="",
        current_name="",
        mode="open",
    ):
        self.dir = tempfile.mkdtemp(prefix="fm-portal-")
        self.result_path = Path(self.dir) / "result.json"
        self.proc = subprocess.Popen(
            [
                sys.executable,
                "-c",
                PORTAL_CALL_SCRIPT,
                str(self.result_path),
                method,
                handle,
                app_id,
                title,
                current_folder,
                current_name,
                mode,
            ],
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            text=True,
        )

    def wait(self, timeout=15.0):
        deadline = time.time() + timeout
        while time.time() < deadline:
            if self.result_path.exists():
                try:
                    data = json.loads(self.result_path.read_text(encoding="utf-8"))
                except json.JSONDecodeError:
                    time.sleep(0.05)
                    continue
                if "error" in data:
                    raise AssertionError(f"portal call failed: {data['error']}")
                return data
            if self.proc.poll() is not None:
                stderr = self.proc.stderr.read() if self.proc.stderr else ""
                raise AssertionError(f"portal helper exited without result: {stderr}")
            time.sleep(0.05)
        raise AssertionError("portal helper timed out")

    def close(self):
        if self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=2)
            except subprocess.TimeoutExpired:
                self.proc.kill()
        shutil.rmtree(self.dir, ignore_errors=True)


def find_window_named(name, timeout=8.0):
    deadline = time.time() + timeout
    while time.time() < deadline:
        result = run(["xdotool", "search", "--onlyvisible", "--name", name])
        ids = [line.strip() for line in result.stdout.splitlines() if line.strip()]
        if ids:
            return ids[-1]
        time.sleep(0.2)
    return None


def wait_window_gone(name, timeout=5.0):
    deadline = time.time() + timeout
    while time.time() < deadline:
        result = run(["xdotool", "search", "--onlyvisible", "--name", name])
        if not result.stdout.strip():
            return True
        time.sleep(0.15)
    return False


def focus_window(wid):
    run(["xdotool", "windowfocus", "--sync", wid])
    run(["xdotool", "windowraise", wid])
    time.sleep(0.15)


def find_window(timeout=40):
    deadline = time.time() + timeout
    while time.time() < deadline:
        result = run(["xdotool", "search", "--onlyvisible", "--name", "Explorador de archivos"])
        ids = [line.strip() for line in result.stdout.splitlines() if line.strip()]
        if ids:
            return ids[-1]
        time.sleep(0.25)
    raise RuntimeError("app window did not appear")


def window_geometry(wid):
    out = subprocess.check_output(["xwininfo", "-id", wid], text=True)
    values = {}
    for line in out.splitlines():
        if ":" in line:
            key, value = line.split(":", 1)
            values[key.strip()] = value.strip()
    return (
        int(values["Absolute upper-left X"]),
        int(values["Absolute upper-left Y"]),
        int(values["Width"]),
        int(values["Height"]),
    )


def screenshot(name, geometry=None):
    root = ART / "_root.png"
    subprocess.run(["import", "-window", "root", str(root)], check=True)
    image = Image.open(root).convert("RGB")
    if geometry is not None:
        x, y, w, h = geometry
        image = image.crop((x, y, x + w, y + h))
    path = ART / f"{name}.png"
    image.save(path)
    return path


def image_diff_count(a_path, b_path, box=None):
    a = Image.open(a_path).convert("RGB")
    b = Image.open(b_path).convert("RGB")
    if box is not None:
        a = a.crop(box)
        b = b.crop(box)
    diff = ImageChops.difference(a, b)
    return sum(1 for pixel in diff.getdata() if pixel != (0, 0, 0))


def key(combo):
    subprocess.run(["xdotool", "key", "--clearmodifiers", combo], check=True)
    time.sleep(0.08)


def type_text(text):
    subprocess.run(["xdotool", "type", "--delay", "35", text], check=True)
    time.sleep(0.1)


def clipboard_text():
    result = run(["xclip", "-selection", "clipboard", "-o"], timeout=5)
    if result.returncode != 0:
        return ""
    return result.stdout


def wait_clipboard(expected, timeout=3.0):
    deadline = time.time() + timeout
    last = ""
    while time.time() < deadline:
        last = clipboard_text()
        if last.strip() == expected.strip():
            return last
        time.sleep(0.1)
    return last


def copy_path_and_check(expected, label):
    key("ctrl+shift+c")
    actual = wait_clipboard(expected)
    if actual.strip() != expected.strip():
        raise AssertionError(f"{label}: expected clipboard {expected!r}, got {actual!r}")


def copy_selection_lines(timeout=3.0):
    before = clipboard_text()
    key("ctrl+c")
    deadline = time.time() + timeout
    last = before
    while time.time() < deadline:
        last = clipboard_text()
        if last.strip() and last != before:
            return [line for line in last.splitlines() if line]
        time.sleep(0.1)
    return [line for line in last.splitlines() if line]


def make_env(home, runtime):
    env = os.environ.copy()
    env.update(
        {
            "HOME": str(home),
            "XDG_CONFIG_HOME": str(home / ".config"),
            "XDG_DATA_HOME": str(home / ".local" / "share"),
            "XDG_CACHE_HOME": str(home / ".cache"),
            "XDG_RUNTIME_DIR": str(runtime),
            "LANG": "C.UTF-8",
            "LC_ALL": "C.UTF-8",
            "LANGUAGE": "es_VE:es",
            "XDG_CURRENT_DESKTOP": "XFCE",
            "XDG_SESSION_TYPE": "x11",
            "RUST_BACKTRACE": "1",
        }
    )
    icds = sorted(Path("/usr/share/vulkan/icd.d").glob("lvp_icd*.json"))
    if icds:
        env["VK_DRIVER_FILES"] = str(icds[0])
        env["VK_ICD_FILENAMES"] = str(icds[0])
    return env


def main():
    if not BIN.exists():
        raise SystemExit(f"missing binary: {BIN}")
    ART.mkdir(exist_ok=True)
    home = Path(tempfile.mkdtemp(prefix="fm-gui-"))
    runtime = home / "run"
    runtime.mkdir(mode=0o700)
    pruebas = home / "Pruebas"
    pruebas.mkdir()
    tabs_root = home / "Tabs"
    tabs_root.mkdir()
    for i in range(1, 61):
        (pruebas / f"archivo_{i:03d}.txt").write_text(f"archivo {i}\n")
    (home / "CarpetaUnica").mkdir()
    tab_dirs = []
    for i in range(1, 26):
        directory = tabs_root / f"Carpeta {i:02d}"
        directory.mkdir()
        tab_dirs.append(directory)

    settings_dir = home / ".config" / "file-manager"
    settings_dir.mkdir(parents=True)
    (settings_dir / "settings.txt").write_text(
        "default_explorer=true\nprevious_explorer=\n"
    )
    env = make_env(home, runtime)
    bus_proc = subprocess.Popen(
        ["dbus-daemon", "--session", "--nofork", "--print-address=1"],
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
    )
    bus_address = bus_proc.stdout.readline().strip()
    if not bus_address:
        bus_proc.terminate()
        raise RuntimeError("dbus-daemon did not print a session address")
    env["DBUS_SESSION_BUS_ADDRESS"] = bus_address
    log_path = ART / "app.log"
    log_file = open(log_path, "w")
    proc = subprocess.Popen(
        [str(BIN), str(pruebas)],
        env=env,
        cwd=str(home),
        stdout=log_file,
        stderr=subprocess.STDOUT,
        start_new_session=True,
    )
    xtest = XTest()
    wid = None
    try:
        wid = find_window()
        time.sleep(2.0)
        if proc.poll() is not None:
            raise RuntimeError(f"app exited early with code {proc.returncode}")
        focus_window(wid)
        geom = window_geometry(wid)
        print(f"window {wid} geometry {geom}")
        wx, wy, ww, wh = geom

        # External folder creation/deletion refreshes the current folder automatically.
        nueva = pruebas / "Zeta Nueva"
        nueva.mkdir()
        time.sleep(1.8)
        key("ctrl+a")
        time.sleep(0.3)
        lines = copy_selection_lines()
        if str(nueva) not in lines or len(lines) != 61:
            raise AssertionError(
                f"auto-refresh did not add new folder: got {len(lines)} lines"
            )
        key("Escape")
        time.sleep(0.2)
        shutil.rmtree(nueva)
        time.sleep(1.8)
        key("ctrl+a")
        time.sleep(0.3)
        lines = copy_selection_lines()
        if str(nueva) in lines or len(lines) != 60:
            raise AssertionError(
                f"auto-refresh did not remove deleted folder: got {len(lines)} lines"
            )
        key("Escape")
        time.sleep(0.2)
        print("auto-refresh add/remove OK")

        for directory in tab_dirs:
            run([str(BIN), str(directory)], env=env, timeout=10)
            time.sleep(0.14)
        time.sleep(0.6)
        if proc.poll() is not None:
            raise RuntimeError(f"app exited while opening tabs: {proc.returncode}")
        focus_window(wid)
        screenshot("tabs_26", geom)

        # Tab search panel: open, wheel scroll, scrollbar/rows move, Escape keeps active tab.
        key("ctrl+shift+a")
        time.sleep(0.5)
        panel_right = wx + ww - (CAPTION_W * 3 + 6)
        panel_left = panel_right - TAB_PANEL_W
        panel_top = wy + TITLEBAR_H - 2
        list_x = panel_left + 170
        list_y = panel_top + 70 + 100
        xtest.move(list_x, list_y)
        time.sleep(0.35)
        shot_open = screenshot("tab_panel_open", geom)
        # The panel opens scrolled to the active (last) tab; wheel up to verify scrolling.
        xtest.wheel(list_x, list_y, down=False, times=4)
        time.sleep(0.5)
        shot_scrolled = screenshot("tab_panel_scrolled", geom)
        panel_list_box = (
            max(0, panel_left - wx + 2),
            panel_top - wy + 70,
            min(ww, panel_right - wx - 12),
            min(wh, panel_top - wy + 70 + 352),
        )
        moved_pixels = image_diff_count(shot_open, shot_scrolled, panel_list_box)
        print(f"tab panel scrolled diff pixels: {moved_pixels}")
        if moved_pixels < 200:
            raise AssertionError("tab panel did not scroll with mouse wheel")
        key("Escape")
        time.sleep(0.35)
        copy_path_and_check(str(tab_dirs[-1]), "active tab before panel search")

        # Tab search filter and Enter selects the matching tab.
        key("ctrl+shift+a")
        time.sleep(0.4)
        type_text("Carpeta 13")
        time.sleep(0.4)
        screenshot("tab_panel_filter", geom)
        key("Return")
        time.sleep(0.5)
        copy_path_and_check(str(tab_dirs[12]), "tab panel search selection")

        # Ctrl+T opens a new tab at HOME (the + button is gone).
        key("ctrl+t")
        time.sleep(0.6)
        copy_path_and_check(str(home), "new tab path")

        # Back to the Pruebas tab via the panel.
        key("ctrl+shift+a")
        time.sleep(0.4)
        type_text("Pruebas")
        time.sleep(0.4)
        key("Return")
        time.sleep(0.5)
        copy_path_and_check(str(pruebas), "Pruebas tab")

        # Switch to large icons.
        key("ctrl+shift+1")
        time.sleep(0.7)
        screenshot("icons_view", geom)

        viewport_w = ww - SIDEBAR_W - SCROLLBAR_GUTTER
        cols = max(1, int(viewport_w // CELL_W))
        cell_w = viewport_w / cols
        list_top = wy + TITLEBAR_H + ADDRESSBAR_H
        list_h = wh - TITLEBAR_H - ADDRESSBAR_H - STATUSBAR_H
        gap_x = wx + SIDEBAR_W + cell_w
        row0_y = list_top + 40
        col0_center_x = wx + SIDEBAR_W + cell_w * 0.5
        print(f"grid cols={cols} cell_w={cell_w:.2f} gap_x={gap_x} list_top={list_top}")

        # Clicking an icon selects exactly that file.
        xtest.click(col0_center_x, list_top + 70)
        time.sleep(0.35)
        lines = copy_selection_lines()
        if lines != [str(pruebas / "archivo_001.txt")]:
            raise AssertionError(f"icon click selection mismatch: {lines}")

        # Ctrl+A selects everything; clicking the gap clears the selection.
        key("ctrl+a")
        time.sleep(0.35)
        all_selected = screenshot("all_selected", geom)
        xtest.click(gap_x, row0_y)
        time.sleep(0.35)
        gap_cleared = screenshot("gap_cleared", geom)
        list_box = (SIDEBAR_W, TITLEBAR_H + ADDRESSBAR_H, ww - SCROLLBAR_GUTTER, wh - STATUSBAR_H)
        cleared_diff = image_diff_count(all_selected, gap_cleared, list_box)
        print(f"gap click cleared selection diff pixels: {cleared_diff}")
        if cleared_diff < 200:
            raise AssertionError("clicking the gap did not clear selection")

        # Marquee starts in the gap, is visible while dragging, and deselects when shrinking.
        xtest.move(gap_x, row0_y)
        time.sleep(0.08)
        xtest.button(1, True)
        time.sleep(0.08)
        xtest.move(gap_x + cell_w * 1.6, row0_y + 10)
        time.sleep(0.25)
        dragging = screenshot("marquee_dragging", geom)
        drag_diff = image_diff_count(gap_cleared, dragging, list_box)
        print(f"marquee drag visible diff pixels: {drag_diff}")
        if drag_diff < 1000:
            raise AssertionError("marquee is not visible while dragging")
        xtest.move(gap_x + 20, row0_y + 10)
        time.sleep(0.25)
        xtest.button(1, False)
        time.sleep(0.35)
        lines = copy_selection_lines()
        if lines != [str(pruebas / "archivo_002.txt")]:
            raise AssertionError(f"shrinking marquee selection mismatch: {lines}")

        # Long marquee with auto-scroll accumulates selection and reaches the true bottom.
        key("Escape")
        time.sleep(0.25)
        end_x = wx + ww - 8
        end_y = list_top + list_h - 6
        points = [(gap_x, row0_y)]
        steps = 12
        for step in range(1, steps + 1):
            t = step / steps
            points.append((gap_x + (end_x - gap_x) * t, row0_y + (end_y - row0_y) * t))
        xtest.drag(points, hold_after=3.2, step_delay=0.025)
        time.sleep(0.5)
        screenshot("marquee_selected", geom)
        lines = copy_selection_lines()
        total_rows = (60 + cols - 1) // cols
        expected = []
        for row in range(total_rows):
            for col in range(1, cols):
                idx = row * cols + col
                if idx < 60:
                    expected.append(str(pruebas / f"archivo_{idx + 1:03d}.txt"))
        print(f"marquee selected {len(lines)} files (expected {len(expected)})")
        if lines != expected:
            raise AssertionError(
                f"marquee selection mismatch: got {len(lines)} lines, "
                f"first={lines[:2]}, last={lines[-2:]}, expected {len(expected)}"
            )
        # Inline rename: clicking the text clears the selected stem and places the caret at the click.
        key("ctrl+Home")
        time.sleep(0.4)
        xtest.click(col0_center_x, list_top + 70)
        time.sleep(0.35)
        key("F2")
        time.sleep(0.45)
        screenshot("rename_open", geom)
        rename_click_x = wx + SIDEBAR_W + cell_w - 12
        rename_click_y = list_top + 112
        xtest.click(rename_click_x, rename_click_y)
        time.sleep(0.25)
        type_text("_x")
        time.sleep(0.25)
        screenshot("rename_clicked", geom)
        key("Return")
        time.sleep(0.6)
        renamed = pruebas / "archivo_001.txt_x"
        if not renamed.exists() or (pruebas / "archivo_001.txt").exists():
            raise AssertionError(
                f"rename click-caret failed: {sorted(p.name for p in pruebas.iterdir())[:3]}"
            )
        print("rename click-caret editing OK")
        key("F2")
        time.sleep(0.45)
        type_text(" nombre largo de prueba para tres lineas")
        time.sleep(0.35)
        screenshot("rename_multiline", geom)
        key("Escape")
        time.sleep(0.35)
        print("rename multiline editing OK")

        # Zoom in/out/reset persists icon_size and changes details row height.
        key("ctrl+shift+5")
        time.sleep(0.6)
        zoom_before = screenshot("zoom_details_100", geom)
        key("ctrl+equal")
        time.sleep(0.5)
        zoom_after = screenshot("zoom_details_112", geom)
        settings_path = home / ".config" / "file-manager" / "settings.txt"
        settings_text = settings_path.read_text() if settings_path.exists() else ""
        if "icon_size=112" not in settings_text:
            raise AssertionError(f"zoom in did not persist icon_size=112: {settings_text!r}")
        details_box = (SIDEBAR_W, TITLEBAR_H + ADDRESSBAR_H, ww - SCROLLBAR_GUTTER, wh - STATUSBAR_H)
        zoom_diff = image_diff_count(zoom_before, zoom_after, details_box)
        print(f"zoom details diff pixels: {zoom_diff}")
        if zoom_diff < 500:
            raise AssertionError("zoom in did not change details rows")
        key("ctrl+minus")
        time.sleep(0.5)
        settings_text = settings_path.read_text() if settings_path.exists() else ""
        if "icon_size=96" not in settings_text:
            raise AssertionError(f"zoom out did not return to icon_size=96: {settings_text!r}")
        key("ctrl+0")
        time.sleep(0.4)
        print("zoom shortcuts OK")

        # Search defaults to the current folder, so a file inside a subfolder is not found.
        subcarpeta = pruebas / "Subcarpeta"
        subcarpeta.mkdir()
        (subcarpeta / "solo_sub.txt").write_text("solo en subcarpeta\n")
        time.sleep(0.5)
        sentinel = "FM-SENTINEL"
        subprocess.run(["xclip", "-selection", "clipboard"], input=sentinel, text=True, check=True)
        time.sleep(0.2)
        key("ctrl+f")
        time.sleep(0.3)
        type_text("solo_sub")
        time.sleep(0.9)
        screenshot("search_current_scope", geom)
        key("Down")
        time.sleep(0.3)
        key("ctrl+a")
        time.sleep(0.3)
        key("ctrl+c")
        time.sleep(0.4)
        got = clipboard_text().strip()
        if got != sentinel:
            raise AssertionError(f"default search should not find subfolder file, got {got!r}")
        key("Escape")
        time.sleep(0.4)
        print("search current-folder scope OK")

        # Select by pattern dialog selects matching visible files.
        key("ctrl+s")
        time.sleep(0.4)
        type_text("*_00?.txt")
        time.sleep(0.4)
        screenshot("select_pattern_dialog", geom)
        key("Return")
        time.sleep(0.5)
        lines = copy_selection_lines()
        expected = [str(pruebas / f"archivo_{idx:03d}.txt") for idx in range(2, 10)]
        if lines != expected:
            raise AssertionError(f"pattern selection mismatch: {lines}")
        print("select by pattern OK")

        # Bulk rename dialog renames the selection and Ctrl+Z restores it.
        key("ctrl+shift+r")
        time.sleep(0.5)
        screenshot("bulk_rename_dialog", geom)
        key("Return")
        time.sleep(0.7)
        for number, idx in enumerate(range(2, 10), start=1):
            renamed_path = pruebas / f"archivo_{idx:03d} ({number}).txt"
            if not renamed_path.exists():
                raise AssertionError(f"bulk rename missing {renamed_path.name}")
        key("ctrl+z")
        time.sleep(0.8)
        for idx in range(2, 10):
            if not (pruebas / f"archivo_{idx:03d}.txt").exists():
                raise AssertionError(f"bulk rename undo missing archivo_{idx:03d}.txt")
        print("bulk rename and undo OK")

        # Thunar-style quick search selects by prefix, Backspace edits it, Esc closes it.
        key("Escape")
        time.sleep(0.25)
        type_text("archivo_059")
        time.sleep(0.45)
        screenshot("quick_search", geom)
        lines = copy_selection_lines()
        if lines != [str(pruebas / "archivo_059.txt")]:
            raise AssertionError(f"quick search selection mismatch: {lines}")
        key("BackSpace")
        time.sleep(0.3)
        key("Escape")
        time.sleep(0.2)
        key("Escape")
        time.sleep(0.2)
        copy_path_and_check(str(pruebas), "quick search backspace keeps folder")
        print("quick search OK")

        # Path completion shows an inline selected suffix, Tab accepts it, Enter navigates.
        key("ctrl+l")
        time.sleep(0.3)
        target = home / "CarpetaUnica"
        type_text(str(target)[:-1])
        time.sleep(0.4)
        screenshot("path_completion_inline", geom)
        key("Tab")
        time.sleep(0.3)
        screenshot("path_completion_tab", geom)
        key("Return")
        time.sleep(0.6)
        copy_path_and_check(str(target), "path autocomplete navigation")
        print("path completion OK")

        # Relative location resolves from HOME like Thunar, even from another folder.
        relative = home / ".prueba_relativa"
        relative.mkdir()
        key("ctrl+l")
        time.sleep(0.3)
        type_text(".prueba")
        time.sleep(0.45)
        screenshot("path_relative_home", geom)
        key("Return")
        time.sleep(0.6)
        copy_path_and_check(str(relative), "relative path resolves from home")
        print("relative path completion OK")

        # Backspace clears quick search, then goes up and keeps going up to root while held.
        retroceso = home / "Retroceso" / "Nivel 1" / "Nivel 2"
        retroceso.mkdir(parents=True)
        key("ctrl+l")
        time.sleep(0.3)
        type_text(str(retroceso))
        time.sleep(0.3)
        key("Return")
        time.sleep(0.6)
        copy_path_and_check(str(retroceso), "navigate to backspace test folder")
        type_text("thunar")
        time.sleep(0.3)
        subprocess.run(
            ["xdotool", "key", "--clearmodifiers", "--repeat", "6", "--delay", "40", "BackSpace"],
            check=True,
        )
        time.sleep(0.4)
        copy_path_and_check(
            str(retroceso), "quick search backspace clears query without leaving folder"
        )
        key("BackSpace")
        time.sleep(0.6)
        key("Escape")
        time.sleep(0.2)
        copy_path_and_check(str(retroceso.parent), "backspace past empty quick search goes up")
        subprocess.run(
            ["xdotool", "key", "--clearmodifiers", "--repeat", "10", "--delay", "40", "BackSpace"],
            check=True,
        )
        time.sleep(1.0)
        key("Escape")
        time.sleep(0.2)
        copy_path_and_check("/", "held backspace keeps going up to root")
        print("quick search backspace-up OK")

        # Dragging a file out of the window offers text/uri-list to an external XDND target.
        arrastre = home / "Arrastre"
        arrastre.mkdir()
        drag_file = arrastre / "informe final.txt"
        drag_file.write_text("hola\n")
        key("ctrl+l")
        time.sleep(0.3)
        type_text(str(arrastre))
        time.sleep(0.3)
        key("Return")
        time.sleep(0.6)
        copy_path_and_check(str(arrastre), "navigate to drag test folder")
        key("ctrl+shift+1")
        time.sleep(0.6)
        viewport_w = ww - SIDEBAR_W - SCROLLBAR_GUTTER
        cols = max(1, int(viewport_w // CELL_W))
        cell_w = viewport_w / cols
        list_top = wy + TITLEBAR_H + ADDRESSBAR_H
        drag_start = (wx + SIDEBAR_W + cell_w * 0.5, list_top + 70)
        target = GtkDropTarget(200, 200)
        target.start()
        try:
            target_center = (target.x + target.width / 2, target.y + target.height / 2)
            xtest.drag(
                [
                    drag_start,
                    (drag_start[0] + 80, drag_start[1] + 10),
                    target_center,
                ],
                hold_after=0.8,
                step_delay=0.05,
            )
            received = target.wait(8.0)
        finally:
            target.close()
        expected_uri = drag_file.as_uri()
        if expected_uri not in received:
            raise AssertionError(
                f"external drag did not deliver {expected_uri!r}: got {received!r}"
            )
        if not drag_file.exists():
            raise AssertionError("external drag removed the source file")
        print("external drag OK")

        # Default explorer registration and live FileManager1 D-Bus service.
        desktop_entry = home / ".local/share/applications/file-manager.desktop"
        xfce_helper = home / ".local/share/xfce4/helpers/file-manager.desktop"
        helpers_rc = home / ".config/xfce4/helpers.rc"
        fdo_service = home / ".local/share/dbus-1/services/org.freedesktop.FileManager1.service"
        xfce_service = home / ".local/share/dbus-1/services/org.xfce.FileManager.service"
        portal_service = (
            home
            / ".local/share/dbus-1/services/org.freedesktop.impl.portal.desktop.filemanager.service"
        )
        portal_file = home / ".local/share/xdg-desktop-portal/portals/filemanager.portal"
        portals_conf = home / ".config/xdg-desktop-portal/portals.conf"
        for path in (
            desktop_entry,
            xfce_helper,
            helpers_rc,
            fdo_service,
            xfce_service,
            portal_service,
            portal_file,
            portals_conf,
        ):
            if not path.exists():
                raise AssertionError(f"default explorer did not create {path}")
        if "org.freedesktop.impl.portal.FileChooser=filemanager;gtk;" not in portals_conf.read_text():
            raise AssertionError(
                f"portals.conf did not select filemanager: {portals_conf.read_text()!r}"
            )
        if "--portal-backend" not in portal_service.read_text():
            raise AssertionError(
                f"portal service entry did not use --portal-backend: {portal_service.read_text()!r}"
            )
        if "FileManager=file-manager" not in helpers_rc.read_text():
            raise AssertionError("helpers.rc did not select file-manager")
        query = run(["xdg-mime", "query", "default", "inode/directory"], env=env)
        if query.stdout.strip() != "file-manager.desktop":
            raise AssertionError(
                f"xdg-mime query returned {query.stdout!r} ({query.stderr!r})"
            )
        helper_query = run(["xfce4-mime-helper", "--query", "FileManager"], env=env)
        if helper_query.stdout.strip() != "file-manager":
            raise AssertionError(
                f"xfce4-mime-helper query returned {helper_query.stdout!r} "
                f"({helper_query.stderr!r})"
            )
        owner = run(
            [
                "dbus-send",
                "--session",
                "--print-reply",
                "--dest=org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus.NameHasOwner",
                "string:org.freedesktop.FileManager1",
            ],
            env=env,
        )
        if "boolean true" not in owner.stdout:
            raise AssertionError(
                f"FileManager1 not owned: {owner.stdout!r} {owner.stderr!r}"
            )
        portal_owner = run(
            [
                "dbus-send",
                "--session",
                "--print-reply",
                "--dest=org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus.NameHasOwner",
                "string:org.freedesktop.impl.portal.desktop.filemanager",
            ],
            env=env,
        )
        if "boolean true" not in portal_owner.stdout:
            raise AssertionError(
                f"portal backend not owned: {portal_owner.stdout!r} {portal_owner.stderr!r}"
            )
        dbus_folder = home / "DesdeDbus"
        dbus_folder.mkdir()
        show = run(
            [
                "dbus-send",
                "--session",
                "--print-reply",
                "--dest=org.freedesktop.FileManager1",
                "/org/freedesktop/FileManager1",
                "org.freedesktop.FileManager1.ShowFolders",
                f"array:string:{dbus_folder.as_uri()}",
                "string:",
            ],
            env=env,
            timeout=10,
        )
        if show.returncode != 0:
            raise AssertionError(
                f"ShowFolders failed: {show.stdout!r} {show.stderr!r}"
            )
        time.sleep(0.8)
        focus_window(wid)
        copy_path_and_check(str(dbus_folder), "D-Bus ShowFolders")
        print("default explorer and D-Bus OK")

        # Portal FileChooser backend: OpenFile picker, SaveFile picker, cancel and Request.Close.
        portal_dir = home / "Portal"
        portal_dir.mkdir()
        portal_file_selected = portal_dir / "seleccion portal.txt"
        portal_file_selected.write_text("contenido portal\n")
        portal_calls = []
        try:
            open_title = "Portal Open File Test"
            open_call = PortalCall(
                env,
                "OpenFile",
                "/org/freedesktop/portal/desktop/request/1_100/portalopen",
                "org.localsend.localsend_app",
                open_title,
                str(portal_dir),
                "",
                "open",
            )
            portal_calls.append(open_call)
            picker_wid = find_window_named(open_title)
            if not picker_wid:
                raise AssertionError("portal OpenFile picker window did not appear")
            focus_window(picker_wid)
            time.sleep(0.3)
            key("ctrl+a")
            time.sleep(0.25)
            key("Return")
            open_result = open_call.wait()
            if open_result["response"] != 0 or open_result["uris"] != [portal_file_selected.as_uri()]:
                raise AssertionError(f"portal OpenFile result mismatch: {open_result!r}")
            if not wait_window_gone(open_title):
                raise AssertionError("portal OpenFile picker window did not close")
            print("portal OpenFile picker OK")

            save_title = "Portal Save File Test"
            save_call = PortalCall(
                env,
                "SaveFile",
                "/org/freedesktop/portal/desktop/request/1_101/portalsave",
                "org.chromium.Thorium",
                save_title,
                str(portal_dir),
                "guardado final.txt",
                "save",
            )
            portal_calls.append(save_call)
            picker_wid = find_window_named(save_title)
            if not picker_wid:
                raise AssertionError("portal SaveFile picker window did not appear")
            focus_window(picker_wid)
            time.sleep(0.3)
            key("Return")
            save_result = save_call.wait()
            expected_save = portal_dir / "guardado final.txt"
            if save_result["response"] != 0 or save_result["uris"] != [expected_save.as_uri()]:
                raise AssertionError(f"portal SaveFile result mismatch: {save_result!r}")
            if not wait_window_gone(save_title):
                raise AssertionError("portal SaveFile picker window did not close")
            print("portal SaveFile picker OK")

            cancel_title = "Portal Cancel Test"
            cancel_call = PortalCall(
                env,
                "OpenFile",
                "/org/freedesktop/portal/desktop/request/1_102/portalcancel",
                "org.localsend.localsend_app",
                cancel_title,
                str(portal_dir),
                "",
                "open",
            )
            portal_calls.append(cancel_call)
            picker_wid = find_window_named(cancel_title)
            if not picker_wid:
                raise AssertionError("portal cancel picker window did not appear")
            focus_window(picker_wid)
            time.sleep(0.3)
            key("Escape")
            cancel_result = cancel_call.wait()
            if cancel_result["response"] != 1 or cancel_result["uris"]:
                raise AssertionError(f"portal cancel result mismatch: {cancel_result!r}")
            if not wait_window_gone(cancel_title):
                raise AssertionError("portal cancel picker window did not close")
            print("portal cancel picker OK")

            close_title = "Portal Close Test"
            close_handle = "/org/freedesktop/portal/desktop/request/1_103/portalclose"
            close_call = PortalCall(
                env,
                "OpenFile",
                close_handle,
                "org.localsend.localsend_app",
                close_title,
                str(portal_dir),
                "",
                "open",
            )
            portal_calls.append(close_call)
            if not find_window_named(close_title):
                raise AssertionError("portal close picker window did not appear")
            close_reply = run(
                [
                    "dbus-send",
                    "--session",
                    "--print-reply",
                    f"--dest=org.freedesktop.impl.portal.desktop.filemanager",
                    close_handle,
                    "org.freedesktop.impl.portal.Request.Close",
                ],
                env=env,
                timeout=10,
            )
            if close_reply.returncode != 0:
                raise AssertionError(
                    f"portal Request.Close failed: {close_reply.stdout!r} {close_reply.stderr!r}"
                )
            close_result = close_call.wait()
            if close_result["response"] != 1 or close_result["uris"]:
                raise AssertionError(f"portal Request.Close result mismatch: {close_result!r}")
            if not wait_window_gone(close_title):
                raise AssertionError("portal Request.Close did not close the picker")
            print("portal Request.Close OK")
        finally:
            for call in portal_calls:
                call.close()

        # xfce4-mime-helper --launch with a file:// URI opens that folder in the running app.
        xfce_dir = home / "DesdeXfce"
        xfce_dir.mkdir()
        launch = run(
            ["xfce4-mime-helper", "--launch", "FileManager", xfce_dir.as_uri()],
            env=env,
            timeout=10,
        )
        if launch.returncode != 0:
            raise AssertionError(
                f"xfce4-mime-helper launch failed: {launch.stdout!r} {launch.stderr!r}"
            )
        time.sleep(1.2)
        focus_window(wid)
        copy_path_and_check(str(xfce_dir), "xfce4-mime-helper file URI")
        print("xfce4-mime-helper URI launch OK")

        # Portal backend service mode: owns its bus name, shows no main window, serves a picker.
        svc_home = Path(tempfile.mkdtemp(prefix="fm-portal-service-"))
        svc_runtime = svc_home / "run"
        svc_runtime.mkdir(mode=0o700)
        svc_settings = svc_home / ".config" / "file-manager"
        svc_settings.mkdir(parents=True)
        (svc_settings / "settings.txt").write_text("default_explorer=true\nprevious_explorer=\n")
        svc_env = make_env(svc_home, svc_runtime)
        svc_bus = subprocess.Popen(
            ["dbus-daemon", "--session", "--nofork", "--print-address=1"],
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
        )
        svc_bus_address = svc_bus.stdout.readline().strip()
        if not svc_bus_address:
            svc_bus.terminate()
            raise RuntimeError("service dbus-daemon did not print a session address")
        svc_env["DBUS_SESSION_BUS_ADDRESS"] = svc_bus_address
        svc_log_file = open(ART / "portal_service.log", "w")
        svc_proc = subprocess.Popen(
            [str(BIN), "--portal-backend"],
            env=svc_env,
            cwd=str(svc_home),
            stdout=svc_log_file,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )
        svc_call = None
        try:
            deadline = time.time() + 10.0
            svc_owned = False
            while time.time() < deadline:
                if svc_proc.poll() is not None:
                    raise AssertionError(
                        f"portal backend service exited early: {svc_proc.returncode}"
                    )
                owned = run(
                    [
                        "dbus-send",
                        "--session",
                        "--print-reply",
                        "--dest=org.freedesktop.DBus",
                        "/org/freedesktop/DBus",
                        "org.freedesktop.DBus.NameHasOwner",
                        "string:org.freedesktop.impl.portal.desktop.filemanager",
                    ],
                    env=svc_env,
                )
                if "boolean true" in owned.stdout:
                    svc_owned = True
                    break
                time.sleep(0.2)
            if not svc_owned:
                raise AssertionError("portal backend service did not own its bus name")
            time.sleep(0.4)
            main_windows = run(
                ["xdotool", "search", "--onlyvisible", "--name", "Explorador de archivos"]
            )
            main_ids = [
                line.strip() for line in main_windows.stdout.splitlines() if line.strip()
            ]
            if len(main_ids) != 1:
                raise AssertionError(
                    f"portal backend service opened an unexpected main window: {main_ids}"
                )
            svc_title = "Portal Service Picker Test"
            svc_call = PortalCall(
                svc_env,
                "OpenFile",
                "/org/freedesktop/portal/desktop/request/1_104/portalservice",
                "org.localsend.localsend_app",
                svc_title,
                str(portal_dir),
                "",
                "open",
            )
            picker_wid = find_window_named(svc_title)
            if not picker_wid:
                raise AssertionError("portal service picker window did not appear")
            focus_window(picker_wid)
            time.sleep(0.3)
            key("ctrl+a")
            time.sleep(0.25)
            key("Return")
            svc_result = svc_call.wait()
            if svc_result["response"] != 0 or svc_result["uris"] != [
                portal_file_selected.as_uri()
            ]:
                raise AssertionError(f"portal service result mismatch: {svc_result!r}")
            if not wait_window_gone(svc_title):
                raise AssertionError("portal service picker window did not close")
            try:
                svc_proc.wait(timeout=8)
            except subprocess.TimeoutExpired:
                raise AssertionError("portal backend service did not exit after picker closed")
            print("portal backend service mode OK")
        finally:
            if svc_call is not None:
                svc_call.close()
            if svc_proc.poll() is None:
                try:
                    os.killpg(svc_proc.pid, signal.SIGTERM)
                    svc_proc.wait(timeout=3)
                except Exception:
                    try:
                        os.killpg(svc_proc.pid, signal.SIGKILL)
                    except Exception:
                        pass
            try:
                svc_bus.terminate()
                svc_bus.wait(timeout=3)
            except Exception:
                try:
                    svc_bus.kill()
                except Exception:
                    pass
            svc_log_file.close()
            shutil.rmtree(svc_home, ignore_errors=True)

        if proc.poll() is not None:
            raise RuntimeError(f"app exited during tests: {proc.returncode}")
        print("GUI TESTS PASSED")
    except Exception:
        try:
            if wid:
                screenshot("failure", window_geometry(wid))
            else:
                screenshot("failure")
        except Exception:
            pass
        log_file.flush()
        print("---- app log tail ----")
        try:
            print(log_path.read_text()[-4000:])
        except Exception:
            pass
        raise
    finally:
        try:
            if proc.poll() is None:
                os.killpg(proc.pid, signal.SIGTERM)
                try:
                    proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    os.killpg(proc.pid, signal.SIGKILL)
        except Exception:
            pass
        try:
            bus_proc.terminate()
            bus_proc.wait(timeout=3)
        except Exception:
            try:
                bus_proc.kill()
            except Exception:
                pass
        log_file.close()
        shutil.rmtree(home, ignore_errors=True)


if __name__ == "__main__":
    main()
