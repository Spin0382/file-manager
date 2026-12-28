#!/usr/bin/env bash
# Measures idle and scripted active-use CPU and memory of the file manager.
#
# By default it starts a private Xephyr display (never the user's display),
# launches the app there with the software Vulkan driver (lavapipe) when
# available, measures idle usage, then drives the UI with synthetic input
# (scripts/xinput.py) while measuring active usage.
#
# Usage:
#   scripts/bench.sh [--binary PATH] [--display :91] [--idle 5] [--active 12]
#   scripts/bench.sh --pid PID [--idle 10]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="${BENCH_BIN:-}"
DISPLAY_NUM="${BENCH_DISPLAY:-:91}"
IDLE_SECONDS="${BENCH_IDLE_SECONDS:-5}"
ACTIVE_SECONDS="${BENCH_ACTIVE_SECONDS:-12}"
ATTACH_PID=""

usage() {
    sed -n '2,11p' "$0" | sed 's/^# \{0,1\}//'
}

while [ $# -gt 0 ]; do
    case "$1" in
        --binary) BIN="$2"; shift 2 ;;
        --display) DISPLAY_NUM="$2"; shift 2 ;;
        --idle) IDLE_SECONDS="$2"; shift 2 ;;
        --active) ACTIVE_SECONDS="$2"; shift 2 ;;
        --pid) ATTACH_PID="$2"; shift 2 ;;
        -h|--help) usage; exit 0 ;;
        *) echo "unknown argument: $1" >&2; usage >&2; exit 2 ;;
    esac
done

if [ -n "$ATTACH_PID" ]; then
    python3 "$ROOT/scripts/measure.py" "$ATTACH_PID" "$IDLE_SECONDS"
    exit 0
fi

if [ -z "$BIN" ]; then
    for candidate in \
        "$ROOT/dist/file-manager-linux-x86_64" \
        "$ROOT/target/release/file-manager"; do
        if [ -x "$candidate" ]; then
            BIN="$candidate"
            break
        fi
    done
fi
if [ -z "$BIN" ] || [ ! -x "$BIN" ]; then
    echo "no executable found; pass --binary PATH" >&2
    exit 2
fi

TMP="$(mktemp -d)"
# Keep the benchmark instance off any running file manager's single-instance
# socket and away from the user's saved pins/favorites.
export XDG_RUNTIME_DIR="$TMP/run"
export XDG_CONFIG_HOME="$TMP/config"
mkdir -p "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME"
XEPHYR_PID=""
APP_PID=""
cleanup() {
    if [ -n "$APP_PID" ]; then
        kill "$APP_PID" 2>/dev/null || true
        wait "$APP_PID" 2>/dev/null || true
    fi
    if [ -n "$XEPHYR_PID" ]; then
        kill "$XEPHYR_PID" 2>/dev/null || true
        wait "$XEPHYR_PID" 2>/dev/null || true
    fi
    rm -rf "$TMP"
}
trap cleanup EXIT

if ! DISPLAY="$DISPLAY_NUM" xdpyinfo >/dev/null 2>&1; then
    Xephyr "$DISPLAY_NUM" -screen 1366x768x24 -nolisten tcp >"$TMP/xephyr.log" 2>&1 &
    XEPHYR_PID=$!
    for _ in $(seq 1 50); do
        if DISPLAY="$DISPLAY_NUM" xdpyinfo >/dev/null 2>&1; then
            break
        fi
        sleep 0.1
    done
    if ! DISPLAY="$DISPLAY_NUM" xdpyinfo >/dev/null 2>&1; then
        echo "Xephyr failed to start on $DISPLAY_NUM:" >&2
        cat "$TMP/xephyr.log" >&2
        exit 1
    fi
fi

ICD=""
for candidate in /usr/share/vulkan/icd.d/lvp_icd.json /usr/share/vulkan/icd.d/lvp_icd.x86_64.json; do
    if [ -f "$candidate" ]; then
        ICD="$candidate"
        break
    fi
done

echo "binary:  $BIN ($(stat -c%s "$BIN") bytes)"
echo "display: $DISPLAY_NUM${ICD:+ (lavapipe: $ICD)}"
if [ -n "$ICD" ]; then
    DISPLAY="$DISPLAY_NUM" VK_ICD_FILENAMES="$ICD" "$BIN" >"$TMP/app.log" 2>&1 &
else
    DISPLAY="$DISPLAY_NUM" "$BIN" >"$TMP/app.log" 2>&1 &
fi
APP_PID=$!

for _ in $(seq 1 60); do
    if ! kill -0 "$APP_PID" 2>/dev/null; then
        echo "app exited during startup:" >&2
        cat "$TMP/app.log" >&2
        exit 1
    fi
    if DISPLAY="$DISPLAY_NUM" xwininfo -root -tree 2>/dev/null | grep -q "Explorador"; then
        break
    fi
    sleep 0.1
done
sleep 1.5

echo
echo "== idle (${IDLE_SECONDS}s) =="
python3 "$ROOT/scripts/measure.py" "$APP_PID" "$IDLE_SECONDS" | tee "$TMP/idle.txt"

echo
echo "== active (scripted input, ~${ACTIVE_SECONDS}s) =="
python3 "$ROOT/scripts/measure.py" "$APP_PID" "$ACTIVE_SECONDS" >"$TMP/active.txt" &
MEASURE_PID=$!

XINPUT=(python3 "$ROOT/scripts/xinput.py")
export DISPLAY="$DISPLAY_NUM"
drive_once() {
    "${XINPUT[@]}" \
        move 683 384 click 1 sleep 0.1 \
        key Down sleep 0.05 key Down sleep 0.05 key Up sleep 0.1 \
        key Page_Down sleep 0.1 key Page_Up sleep 0.1 \
        key F5 sleep 0.3 \
        key ctrl+f sleep 0.2 type abc sleep 0.1 key BackSpace sleep 0.1 key Escape sleep 0.15 \
        key ctrl+l sleep 0.2 key Escape sleep 0.15 \
        key alt+Up sleep 0.35 key alt+Left sleep 0.35 key alt+Right sleep 0.35 \
        key ctrl+t sleep 0.35 key ctrl+w sleep 0.35 \
        move 683 384 click 3 sleep 0.3 key Escape sleep 0.15 \
        move 683 384 click 5 click 5 click 5 click 4 click 4 click 4 sleep 0.15 \
        key ctrl+a sleep 0.1 key Escape sleep 0.1 \
        key alt+Return sleep 0.35 key Escape sleep 0.2 \
        key F5 sleep 0.3
}
deadline=$(( $(date +%s) + ACTIVE_SECONDS ))
while [ "$(date +%s)" -lt "$deadline" ]; do
    drive_once
done

wait "$MEASURE_PID"
cat "$TMP/active.txt"

echo
echo "== summary (KB, CPU % of one core) =="
python3 - "$TMP/idle.txt" "$TMP/active.txt" <<'PY'
import re
import sys


def parse(path):
    text = open(path).read()
    out = {}
    for key in ("cpu%", "vmrss", "rssanon", "pss", "threads"):
        match = re.search(rf"{re.escape(key)}=([0-9.]+)", text)
        if match:
            out[key] = match.group(1)
    return out


idle, active = parse(sys.argv[1]), parse(sys.argv[2])
print(f"{'':8} {'RssAnon':>10} {'PSS':>10} {'VmRSS':>10} {'CPU%':>7} {'threads':>7}")
for name, row in (("idle", idle), ("active", active)):
    print(
        f"{name:8} {row.get('rssanon', '?'):>10} {row.get('pss', '?'):>10} "
        f"{row.get('vmrss', '?'):>10} {row.get('cpu%', '?'):>7} {row.get('threads', '?'):>7}"
    )
PY

if [ -n "$ICD" ]; then
    echo
    echo "note: Xephyr + lavapipe is software rendering, so absolute memory and CPU"
    echo "      include the software driver; compare runs against each other."
fi
