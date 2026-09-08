#!/usr/bin/env bash
set -euo pipefail

APP_DIR=/opt/aor-dv-web-bridge
SERVICE=aor-dv-web-bridge

if [[ -x ./aor-dv-web-bridge ]]; then
  BIN=./aor-dv-web-bridge
elif [[ -x target/release/aor-dv-web-bridge ]]; then
  BIN=target/release/aor-dv-web-bridge
else
  echo "aor-dv-web-bridge binary not found." >&2
  echo "Package install: run this script from the extracted package root." >&2
  echo "Source install: run cargo build --release first." >&2
  exit 1
fi

sudo useradd --system --home "$APP_DIR" --shell /usr/sbin/nologin aorbridge 2>/dev/null || true
sudo usermod -aG dialout aorbridge

sudo install -d -o root -g root -m 0755 "$APP_DIR"
sudo install -m 0755 "$BIN" "$APP_DIR/aor-dv-web-bridge"
sudo install -m 0640 config.toml "$APP_DIR/config.toml"
sudo install -m 0644 README.md "$APP_DIR/README.md"
sudo install -m 0644 systemd/aor-dv-web-bridge.service /etc/systemd/system/aor-dv-web-bridge.service

sudo systemctl daemon-reload
sudo systemctl enable --now "$SERVICE"
sudo systemctl status "$SERVICE" --no-pager
