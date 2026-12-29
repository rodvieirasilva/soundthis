#!/usr/bin/env bash
# Omarchy theme-set hook: notifies the local SoundThis server to reload theme colors.
set -euo pipefail

CONFIG_FILE="${XDG_CONFIG_HOME:-$HOME/.config}/soundthis/config.toml"
PORT="${SOUNDTHIS_PORT:-9697}"
PROTOCOL="${SOUNDTHIS_PROTOCOL:-http}"

if [[ -f "$CONFIG_FILE" ]]; then
  if [[ -z "${SOUNDTHIS_PORT:-}" ]]; then
    cfg_port=$(grep -E '^[[:space:]]*port[[:space:]]*=' "$CONFIG_FILE" | head -n1 | sed -E 's/.*=[[:space:]]*([0-9]+).*/\1/' || true)
    [[ -n "$cfg_port" ]] && PORT="$cfg_port"
  fi
  if [[ -z "${SOUNDTHIS_PROTOCOL:-}" ]]; then
    cfg_proto=$(grep -E '^[[:space:]]*protocol[[:space:]]*=' "$CONFIG_FILE" | head -n1 | sed -E 's/.*=[[:space:]]*"([^"]+)".*/\1/' || true)
    [[ -n "$cfg_proto" ]] && PROTOCOL="$cfg_proto"
  fi
fi

curl -kfsS --max-time 2 -X POST "${PROTOCOL}://127.0.0.1:${PORT}/api/v1/theme/reload" >/dev/null 2>&1 || true
