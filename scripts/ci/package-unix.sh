#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 4 ]]; then
  echo "usage: $0 <binary> <package-name> <platform-description> <include-systemd:0|1>" >&2
  exit 2
fi

binary="$1"
package_name="$2"
platform_description="$3"
include_systemd="$4"

if [[ ! -f "$binary" ]]; then
  echo "binary not found: $binary" >&2
  exit 1
fi

root="$(cd "$(dirname "$0")/../.." && pwd)"
dist="$root/dist"
stage="$dist/$package_name"

rm -rf "$stage"
mkdir -p "$stage"
install -m 0755 "$binary" "$stage/aor-dv-web-bridge"
cp "$root/config.toml" "$stage/config.toml"
cp "$root/README.md" "$stage/README.md"
cp "$root/LICENSE" "$stage/LICENSE"

cat > "$stage/PLATFORM.txt" <<TXT
AOR DV Web Bridge 0.12.0
Package: $package_name
Platform: $platform_description

The service starts without opening the serial device. Open the Web UI and press Connect to attach AR-DV1 / AR-DV3 / AR-DV10.
TXT

if [[ "$include_systemd" == "1" ]]; then
  mkdir -p "$stage/systemd"
  cp "$root/systemd/aor-dv-web-bridge.service" "$stage/systemd/"
  cp "$root/systemd/install-example.sh" "$stage/systemd/"
  chmod +x "$stage/systemd/install-example.sh"
fi

mkdir -p "$dist"
tar -C "$dist" -czf "$dist/$package_name.tar.gz" "$package_name"
echo "$dist/$package_name.tar.gz"
