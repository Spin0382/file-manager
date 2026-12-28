#!/usr/bin/env bash
# Measures idle and scripted active-use CPU and memory of the file manager.
#
# By default it starts a private Xephyr display (never the user's display),
# launches the app there with the software Vulkan driver (lavapipe) when
# available, measures idle usage, then drives the UI with synthetic input
# (scripts/xinput.py) while measuring active usage.
#
# Usage:
#   scripts/bench.sh [--binary PATH] [--display :91] [--idle 5] [--active 10]
#   scripts/bench.sh --pid PID [--idle 10]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="${BENCH_BIN:-}"
DISPLAY_NUM="${BENCH_DISPLAY:-:91}"
IDLE_SECONDS="${BENCH_IDLE_SECONDS:-5}"
ACTIVE_SECONDS="${BENCH_ACTIVE_SECONDS:-10}"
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
"${XINPUT[@]}" \
    move 683 384 click 1 sleep 0.15 \
    key Down sleep 0.05 key Down sleep 0.05 key Down sleep 0.05 key Up sleep 0.1 \
    key Page_Down sleep 0.15 key Page_Up sleep 0.15 \
    key F5 sleep 0.4 \
    key ctrl+f sleep 0.3 type abc sleep 0.2 key BackSpace sleep 0.1 key Escape sleep 0.2 \
    key ctrl+l sleep 0.3 key Escape sleep 0.2 \
    key alt+Up sleep 0.5 key alt+Left sleep 0.5 key alt+Right sleep 0.5 \
    key ctrl+t sleep 0.5 key ctrl+w sleep 0.5 \
    move 683 384 click 3 sleep 0.4 key Escape sleep 0.2 \
    move 683 384 click 5 click 5 click 5 click 5 click 4 click 4 click 4 click 4 sleep 0.2 \
    key ctrl+a sleep 0.15 key Escape sleep 0.15 \
    key alt+Return sleep 0.5 key Escape sleep 0.3 \
    key F5 sleep 0.4

wait "$MEASURE_PID"
cat "$TMP/active.txt"

if [ -n "$ICD" ]; then
    echo
    echo "note: Xephyr + lavapipe is software rendering, so absolute memory and CPU"
    echo "      include the software driver; compare runs against each other."
fi
