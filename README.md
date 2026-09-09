# AOR DV Web Bridge

A cross-platform Rust application that exposes a browser-based control console for **AOR AR-DV1, AR-DV3 and AR-DV10** receivers.

The receiver connects to the host through USB virtual serial / UART. The Rust service owns the serial connection, translates WebSocket requests into AOR commands, parses replies and asynchronous status, and serves a built-in Web GUI. No Node.js or separate frontend build is required.

```text
Browser
   │ HTTP + WebSocket / JSON
   ▼
AOR DV Web Bridge (Rust + axum)
   │ serialized command actor
   ▼
USB serial / VCP, normally 115200 8N1
   ▼
AR-DV1 / AR-DV3 / AR-DV10
```

## Main features

- One Web GUI for AR-DV1, AR-DV3 and AR-DV10.
- Automatic receiver model detection through `WI`.
- Manual serial connect/disconnect from the Web GUI.
- Serial-port discovery on Windows, Linux and macOS without opening the port.
- Optional automatic reconnect after an already-connected USB serial device is momentarily disconnected.
- Single serial command actor to prevent command/reply races between multiple WebSocket clients.
- Result-code and multiline response handling (`20`, `21`, error result codes, asynchronous output).
- Light, dark and system-following Web themes.
- Responsive desktop/mobile GUI.
- Windows native service plus a system-tray helper.
- systemd deployment example for Linux and Raspberry Pi.
- GitHub Actions builds distributable packages for Windows x86_64, macOS ARM64, Linux x86_64/ARM64 and Raspberry Pi 5/4.

## Receiver controls

The GUI currently covers the major remote-control functions needed for daily use and programming:

- VFO A/B/Z selection and frequency tuning.
- Frequency step and step-adjust.
- FM, AM, USB, LSB, CW and supported digital modes.
- D-STAR, D-CR/NXDN, P25 and DMR controls.
- TETRA controls where supported by the receiver model.
- IF bandwidth, AGC, squelch and signal status.
- DMR Color Code / Slot, NXDN RAN and P25 NAC.
- Receiver status parsing (`RX`) with automatic idle-time refresh, plus optional squelch-open event output (`LC`).
- Memory channel read/select/write/delete.
- Memory Bank list view for all 50 channels.
- Inline Memory Bank batch editing with diff-only writes.
- Memory CSV import/export and Excel/Calc paste support.
- Memory Bank copy and channel-range clear tools.
- Search Bank read/write/start/delete.
- Search Bank 00-39 list view and batch editing.
- Search Bank CSV import/export and spreadsheet paste support.
- Receiver-native memory scan/search/VFO-search operations where supported.
- Receiver SD recording start/stop/status/directory control.
- Optional Raw AOR command console for debugging.

## TETRA GSSI

TETRA GSSI control is available for all three supported models in this project:

- **AR-DV1**: GSSI supported; Home Frequency is handled automatically.
- **AR-DV3**: GSSI behavior follows AR-DV1; Home Frequency is handled automatically.
- **AR-DV10**: GSSI supported; `TK HOM` is used for Home Frequency.

Implemented GSSI operations include:

- Start / stop GSSI.
- SINGLE / MULTI mode.
- Bookmark list, add/update, delete and clear.
- GSSI list, add/update, delete and clear.
- DV10 Home Frequency read/write.
- Bookmark and GSSI-list counts in the status panel.

The receiver-side optional GSSI PRO feature must already be activated. The Web GUI intentionally does not provide an activation-key field because activation keys should not appear in ordinary WebSocket/serial logs.

## Receiver compatibility notes

The three models share many commands, but the application uses model-specific capabilities instead of blindly sending identical commands.

Examples:

- AR-DV10 does not expose normal `AG` audio gain through the supplied command summary.
- AR-DV10 Noise Squelch uses the documented 0-39 range.
- AR-DV10 does not expose `TS` or `VS` in the supplied command summary.
- AR-DV1 / AR-DV3 and AR-DV10 differ in GSSI Home Frequency handling.
- Frequency limits and command availability are validated by model where known.


### Automatic live receiver status

After a user manually connects a receiver, the serial actor can refresh `RX` state automatically. This keeps the frequency, receive mode, S-meter/squelch and the top status area current without requiring repeated clicks on **Refresh RX**.

The refresh is intentionally serialized with every other receiver operation:

```text
idle serial connection
  ↓
periodic RX status read
  ↓
WebSocket state update

foreground command / Memory list / Search list / SD / GSSI read starts
  ↓
automatic RX polling pauses
  ↓
complete response is consumed (including multiline 21 → 20 replies)
  ↓
full poll interval elapses
  ↓
automatic RX polling resumes
```

This avoids interleaving a background `RX` query with another command response. Automatic status events update connected browsers but are not appended to the browser debug log, preventing the log from growing continuously.

Configuration:

```toml
[serial]
status_poll_enabled = true
status_poll_interval_ms = 750
```

The interval is clamped to a minimum of 250 ms. A longer interval can be used if scan/search performance is more important than UI update latency. The service still does not open the serial port at startup; polling begins only after a successful manual **Connect Device**.

## Serial lifecycle and automatic reconnect

Starting the application **does not open or probe the receiver serial port**. This is intentional so the Web service can remain available while the receiver is unplugged or while another serial debugging tool is being used.

Normal lifecycle:

```text
Start application
  ↓
HTTP/WebSocket server runs
  ↓
Serial remains closed
  ↓
User presses Connect in the Web GUI
  ↓
Open selected COM/tty device
  ↓
Run receiver bootstrap and begin control
```

When `auto_reconnect = true`, automatic reconnect becomes armed only after a real serial connection has been established. If the USB cable glitches, the serial adapter resets, or the device disappears after that point, the service will retry the same port at the configured interval.

```text
Connected receiver
  ↓
USB transient disconnect / read EOF / serial I/O failure
  ↓
State becomes Reconnecting
  ↓
Retry original path + baud
  ↓
Device returns
  ↓
Run bootstrap again and restore control
```

Pressing **Disconnect** manually cancels the reconnect loop. Service startup alone never arms reconnect.

## Configuration

The default configuration file is `config.toml` in the application working directory.

```toml
[server]
bind = "0.0.0.0:8080"
allow_raw = false
ws_token = ""

[serial]
path = "/dev/ttyUSB0" # Windows example: "COM3"
baud = 115200
command_timeout_ms = 2500
auto_reconnect = true
reconnect_delay_ms = 1500
status_poll_enabled = true
status_poll_interval_ms = 750

[logging]
level = "info"
```

`path` and `baud` are defaults for the Web GUI. They are not validated at application startup.

`ws_token = ""` disables WebSocket token authentication. Set a long random value when the service is exposed beyond a trusted host/network.

Run with another config file:

```bash
./aor-dv-web-bridge --config /path/to/config.toml
```

## Build requirements

The project declares Rust **1.85** as its minimum supported Rust version.

```bash
cargo build --release --locked
```

For development:

```bash
cargo check --all-targets --all-features
cargo test --locked
```

`Cargo.lock` should be committed to the repository for reproducible application builds.

## Run from source

Linux / macOS:

```bash
cargo build --release --locked
./target/release/aor-dv-web-bridge
```

Windows PowerShell:

```powershell
cargo build --release --locked
.\target\release\aor-dv-web-bridge.exe
```

Then open:

```text
http://127.0.0.1:8080/
```

For LAN access, keep `server.bind = "0.0.0.0:8080"` and allow the port through the host firewall as appropriate.

## Windows

### Serial ports

The Web GUI can enumerate available Windows COM ports such as `COM3`, `COM4` and `COM10`. USB metadata is shown when available. Enumeration does not claim/open the device.

A Windows-oriented configuration example is included as:

```text
config.windows.toml.example
```

### Windows Service

The backend supports the native Windows Service Control Manager; NSSM is not required.

From an elevated PowerShell / Command Prompt:

```powershell
.\aor-dv-web-bridge.exe install-service --config "C:\Program Files\AOR DV Web Bridge\config.toml"
sc.exe start AorDvWebBridge
```

Remove the service:

```powershell
.\aor-dv-web-bridge.exe uninstall-service
```

The release package also includes helper scripts:

```text
windows/install-service.ps1
windows/uninstall-service.ps1
windows/start-tray.ps1
```

### Windows system tray

Windows builds include:

```text
aor-dv-web-bridge-tray.exe
```

The tray helper runs in the logged-in user session while the backend runs as a Windows Service. Its context menu provides:

- Open Web Console.
- Start Service.
- Restart Service.
- Stop Service.
- Exit Tray Helper.

Exiting the tray helper does not stop the backend service. Service-control actions may request UAC elevation when required.

## Linux / Raspberry Pi

### Serial permission

Typical devices are:

```text
/dev/ttyUSB0
/dev/ttyACM0
/dev/serial/by-id/...
```

The supplied systemd example uses an `aorbridge` account in the `dialout` group.

Useful discovery commands:

```bash
ls -l /dev/ttyUSB* /dev/ttyACM* 2>/dev/null
journalctl -k -n 50
```

### systemd installation

After a release build:

```bash
./systemd/install-example.sh
```

Or install manually:

```bash
sudo useradd --system --home /opt/aor-dv-web-bridge --shell /usr/sbin/nologin aorbridge || true
sudo usermod -aG dialout aorbridge
sudo mkdir -p /opt/aor-dv-web-bridge
sudo install -m 0755 target/release/aor-dv-web-bridge /opt/aor-dv-web-bridge/aor-dv-web-bridge
sudo install -m 0640 config.toml /opt/aor-dv-web-bridge/config.toml
sudo install -m 0644 systemd/aor-dv-web-bridge.service /etc/systemd/system/aor-dv-web-bridge.service
sudo systemctl daemon-reload
sudo systemctl enable --now aor-dv-web-bridge
```

Useful commands:

```bash
sudo systemctl status aor-dv-web-bridge
sudo journalctl -u aor-dv-web-bridge -f
sudo systemctl restart aor-dv-web-bridge
sudo systemctl stop aor-dv-web-bridge
```

## SD recording

The current recording feature controls the receiver's own SD recorder:

- `SD REC` — start receiver recording.
- `SD REC/` — stop receiver recording.
- `SD PST` — read SD/recording state.
- `SD DIR` — list receiver SD files.

For AR-DV1, recording start/stop may not return an ordinary acknowledgement. The backend therefore verifies the resulting state with `SD PST` instead of treating a missing immediate ACK as a definite failure.

The current serial command set does **not** transfer WAV file contents to the host. Audio files remain on the receiver SD card.

Host-side USB audio capture (WASAPI on Windows, ALSA/PipeWire on Linux) is a separate future audio path and is not required for the existing SD-recording control.

## Scan and search design

Scanning/searching should be executed by the receiver's own engine. In particular, AR-DV3 documentation advises storing search/scan settings in the radio and starting operations such as `SS` / `MS` rather than stepping frequencies from the PC through repeated `RF` and status commands.

The bridge follows this approach to avoid unnecessary serial round trips and degraded scanning speed.

## WebSocket API overview

Examples:

Serial lifecycle:

```json
{"op":"list_serial_ports"}
{"op":"connect_serial","path":"/dev/ttyUSB0","baud":115200}
{"op":"disconnect_serial"}
```

VFO/control:

```json
{"op":"select_vfo","vfo":"A"}
{"op":"set_step","khz":12.5}
{"op":"set_step_adjust","khz":0}
{"op":"set_if_bandwidth","value":3}
{"op":"set_agc","value":0}
```

Memory:

```json
{"op":"read_memory","bank":0,"channel":1}
{"op":"select_memory","bank":0,"channel":1}
{"op":"list_memory_bank","bank":0}
{"op":"delete_memory","bank":0,"channel":1}
{"op":"copy_memory_bank","source_bank":0,"target_bank":1,"commit":true}
{"op":"clear_memory_range","bank":0,"start_channel":10,"end_channel":25,"commit":true}
```

Search:

```json
{"op":"read_search_bank","bank":0}
{"op":"list_search_banks"}
{"op":"start_search","bank":0}
{"op":"delete_search_bank","bank":0}
```

GSSI:

```json
{"op":"gssi_start"}
{"op":"gssi_stop"}
{"op":"gssi_set_single_mode","single":false}
{"op":"gssi_list_bookmarks"}
{"op":"gssi_list_groups"}
```

Recording:

```json
{"op":"recording_status"}
{"op":"recording_start"}
{"op":"recording_stop"}
{"op":"recording_directory"}
```

## Health endpoint

`GET /healthz` reports the Web service independently from receiver connectivity. A disconnected receiver does not make the HTTP service unhealthy.

This is intentional for systemd, Windows Service and reverse-proxy monitoring.

## Web UI deployment note

The Web GUI is embedded into the Rust executable using `include_str!`. Changing `static/index.html` requires rebuilding and redeploying the binary; copying only the HTML file next to an already-built executable will not change the served page.

A reliable update sequence on Linux is:

```bash
cargo build --release --locked
sudo systemctl stop aor-dv-web-bridge
sudo install -m 0755 target/release/aor-dv-web-bridge /opt/aor-dv-web-bridge/aor-dv-web-bridge
sudo systemctl start aor-dv-web-bridge
```

## GitHub Actions CI and release packages

The workflow is located at:

```text
.github/workflows/ci.yml
```

Current build/package matrix:

| Package | Target | Intended platform |
|---|---|---|
| `aor-dv-web-bridge-windows-x86_64.zip` | `x86_64-pc-windows-msvc` | Windows x86_64 |
| `aor-dv-web-bridge-macos-arm64.tar.gz` | `aarch64-apple-darwin` | Apple Silicon macOS |
| `aor-dv-web-bridge-linux-x86_64.tar.gz` | `x86_64-unknown-linux-gnu` | Linux x86_64 |
| `aor-dv-web-bridge-linux-arm64.tar.gz` | `aarch64-unknown-linux-gnu` | Generic Linux ARM64 |
| `aor-dv-web-bridge-raspberry-pi-5-arm64.tar.gz` | `aarch64-unknown-linux-gnu` | Raspberry Pi 5 / Raspberry Pi OS 64-bit |
| `aor-dv-web-bridge-raspberry-pi-4-arm64.tar.gz` | `aarch64-unknown-linux-gnu` | Raspberry Pi 4 / Raspberry Pi OS 64-bit |


The Linux ARM64 and Raspberry Pi 5/4 packages intentionally use the same generic ARM64 executable. Separate archive names make deployment clearer without requiring CPU-specific binaries for an I/O-bound application.

For pushes and pull requests the workflow performs check/test/release builds and uploads build artifacts. When a `v*` tag is pushed, the release job downloads the generated packages, creates `SHA256SUMS.txt`, and publishes the files as GitHub Release assets.

## Project layout

```text
.
├── Cargo.toml
├── Cargo.lock
├── config.toml
├── config.windows.toml.example
├── README.md
├── src/
│   ├── app.rs
│   ├── commands.rs
│   ├── config.rs
│   ├── main.rs
│   ├── model.rs
│   ├── protocol.rs
│   ├── serial_actor.rs
│   ├── windows_service.rs
│   ├── ws.rs
│   └── bin/
│       └── aor-dv-web-bridge-tray.rs
├── static/
│   └── index.html
├── systemd/
│   ├── aor-dv-web-bridge.service
│   └── install-example.sh
├── windows/
│   ├── install-service.ps1
│   ├── start-tray.ps1
│   └── uninstall-service.ps1
├── scripts/ci/
│   ├── package-unix.sh
│   └── package-windows.ps1
└── .github/workflows/
    └── ci.yml
```

## Security notes

- Keep `allow_raw = false` unless raw receiver commands are explicitly needed for debugging.
- Set `ws_token` when exposing the service outside a trusted local environment.
- Prefer a reverse proxy with TLS for remote access.
- Do not expose receiver activation keys or other secrets through ordinary command logs.
- The Windows tray helper and backend service are intentionally separate processes because Windows services run outside the normal interactive desktop session.

## License

See `LICENSE`.


## Web GUI 語言

支援 English、繁體中文、日本語即時切換，並使用 localStorage 記住選擇。
