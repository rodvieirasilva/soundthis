#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUTPUT="${1:-${ROOT_DIR}/docs/screenshots/omarchy-panel.png}"

echo "📸 Capturing Omarchy desktop widget screenshot..." >&2

TEMP_CARD=""
cleanup() {
  if [[ -n "${TEMP_CARD:-}" ]]; then
    rm -f "$TEMP_CARD"
  fi
}
trap cleanup EXIT INT TERM

# 1. Verify dependencies
for cmd in grim hyprctl jq qs pgrep magick; do
  if ! command -v "$cmd" >/dev/null 2>&1; then
    echo "⚠️ Required tool '$cmd' not found. Cannot capture widget." >&2
    exit 1
  fi
done

# 2. Sync plugin files to user config and ensure Omarchy shell is updated
PLUGIN_DEST="${XDG_CONFIG_HOME:-$HOME/.config}/omarchy/plugins/soundthis"
if [ -d "$PLUGIN_DEST" ]; then
  if ! cmp -s "${ROOT_DIR}/plugin/Panel.qml" "${PLUGIN_DEST}/Panel.qml"; then
    cp -f "${ROOT_DIR}/plugin/Panel.qml" "${PLUGIN_DEST}/Panel.qml"
    omarchy restart shell 2>/dev/null || true
    sleep 1.2
  fi
fi

# 3. Find Quickshell process
PID=$(pgrep -x quickshell | head -n 1 || true)
if [ -z "$PID" ]; then
  echo "⚠️ Quickshell is not running. Please start Omarchy shell first." >&2
  exit 1
fi

# 4. Ensure soundthis server is running for live preview
PORT="${SOUNDTHIS_PORT:-9697}"
if ! curl -kfsS --max-time 1 "http://127.0.0.1:${PORT}/api/v1/status" >/dev/null 2>&1; then
  echo "ℹ️ SoundThis service is not active, starting temporarily..." >&2
  systemctl --user start soundthis 2>/dev/null || true
  sleep 1
fi

# 5. Calculate exact panel geometry based on primary display (monitor id 0)
MONITOR=$(hyprctl monitors -j | jq -r '(.[] | select(.id == 0)) // .[0]')
MON_X=$(echo "$MONITOR" | jq -r '.x')
MON_Y=$(echo "$MONITOR" | jq -r '.y')
MON_W=$(echo "$MONITOR" | jq -r '.width')

# The Omarchy SoundThis panel card has width=360, height=326, anchored 30px from right margin
CARD_X=$(( MON_X + MON_W - 390 ))
CARD_Y=$(( MON_Y + 31 ))
CARD_W=360
CARD_H=326
GEOM="${CARD_X},${CARD_Y} ${CARD_W}x${CARD_H}"

# 6. Open widget via quickshell IPC
qs ipc --pid "$PID" call soundthis open
sleep 0.6

# 7. Capture widget card cleanly
TEMP_CARD=$(mktemp /tmp/soundthis_card_XXXXXX.png)
grim -g "$GEOM" "$TEMP_CARD"

# 8. Close widget
qs ipc --pid "$PID" call soundthis close

# 9. Frame card centered on a 680x600 canvas (#1a1b26) matching web-client.png
mkdir -p "$(dirname "$OUTPUT")"
magick -size 680x600 xc:"#1a1b26" "$TEMP_CARD" -gravity center -composite "$OUTPUT"

echo "✅ Successfully captured Omarchy widget screenshot: $OUTPUT" >&2
