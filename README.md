# aor-dv-web-bridge

Cross-platform Rust WebSocket → serial bridge and browser GUI for **AOR AR-DV1 / AR-DV3 / AR-DV10** receivers. Supports Linux, Raspberry Pi (ARM64) and Windows x86_64.

```text
Browser GUI
   │ WebSocket / JSON
   ▼
Rust + axum
   │ single serial command actor
   ▼
USB VCP / serial 115200 8N1
   ▼
AR-DV1 / AR-DV3 / AR-DV10
```

## Features

- `config.toml` configuration in the project/application root; environment variables are no longer required for normal startup.
- `--config /path/to/config.toml` for systemd or alternate deployments.
- Built-in responsive browser GUI, no Node.js/npm build step.
- Manual serial lifecycle from the Web GUI: the daemon starts without opening/probing `/dev/ttyUSB*`; press **Connect** to attach and **Disconnect** to release the port.
- Serial path/baud can be temporarily overridden from the browser for debugging.
- One-command-at-a-time command serialization.
- Best-effort device bootstrap after manual connect: `RE1` → `WI` → `VR` → `RX`.
- AR-DV1 / AR-DV3 / AR-DV10 model detection via `WI`.
- Optional WebSocket token authentication.
- Optional raw AOR command console.
- Receiver-native Search / Scan / VFO Search controls.
- systemd service and installation example.
- Windows native Service Control Manager integration (`install-service` / `uninstall-service`).
- Serial-port auto enumeration in the Web GUI (`/dev/ttyUSB*`, `/dev/ttyACM*`, `COMx`) without opening the device.
- GitHub Actions CI for Rust 1.85 on Linux and Windows.

## Supported platforms

- Linux x86_64
- Linux ARM64 / Raspberry Pi
- Windows x86_64

The browser GUI and WebSocket API are identical on all platforms. Platform-specific differences are limited to device naming and service management.

## Build

```bash
cargo build --release
```

Binary:

```text
target/release/aor-dv-web-bridge
```

## Configuration

Edit the `config.toml` in the project root:

```toml
[server]
bind = "0.0.0.0:8080"
allow_raw = false
ws_token = ""

[serial]
path = "/dev/ttyUSB0" # Windows: "COM3"
baud = 115200
command_timeout_ms = 2500

[logging]
level = "info"
```

`ws_token = ""` disables WebSocket authentication. If the service is exposed to a LAN or reverse proxy, set a long random token.

The `[serial]` values are **defaults only at daemon startup**. The service does not test whether the path exists and does not open the port until the browser sends `connect_serial`. This allows systemd to stay up while the receiver is unplugged or while debugging another serial path.

## Run

From the project directory:

```bash
./target/release/aor-dv-web-bridge
```

The binary automatically reads:

```text
./config.toml
```

Or specify another file:

```bash
./target/release/aor-dv-web-bridge --config /etc/aor-dv-web-bridge/config.toml
```

Open:

```text
http://<host>:8080/
```


## Windows

Build with Rust 1.85 or newer:

```powershell
cargo build --release
.\target\release\aor-dv-web-bridge.exe
```

Open `http://127.0.0.1:8080/`. The Web GUI can enumerate available COM ports and lets you select one before pressing **Connect**. Enumeration itself does not open the receiver.

A Windows-oriented configuration example is provided as `config.windows.toml.example`.

### Native Windows service

Run PowerShell or Command Prompt as Administrator. The binary contains native Windows Service Control Manager support; NSSM is not required.

```powershell
.\target\release\aor-dv-web-bridge.exe install-service --config "C:\Program Files\AOR DV Web Bridge\config.toml"
sc.exe start AorDvWebBridge
```

Remove it with:

```powershell
.\target\release\aor-dv-web-bridge.exe uninstall-service
```

Or use the helper scripts after a release build:

```powershell
.\windows\install-service.ps1
.\windows\uninstall-service.ps1
```

The Windows service still follows the same manual serial lifecycle: service startup does **not** open COM3 or any other serial port. Open the Web GUI and press Connect when you want to attach the receiver.

## Linux / Raspberry Pi serial permissions

Identify the receiver serial device:

```bash
ls -l /dev/ttyUSB* /dev/ttyACM* 2>/dev/null
journalctl -k -n 50
```

The systemd example uses an `aorbridge` service account in the `dialout` group.

## systemd deployment example

After building the release binary:

```bash
sudo useradd --system --home /opt/aor-dv-web-bridge --shell /usr/sbin/nologin aorbridge || true
sudo usermod -aG dialout aorbridge

sudo mkdir -p /opt/aor-dv-web-bridge
sudo install -m 0755 target/release/aor-dv-web-bridge /opt/aor-dv-web-bridge/aor-dv-web-bridge
sudo install -m 0640 config.toml /opt/aor-dv-web-bridge/config.toml
sudo install -m 0644 README.md /opt/aor-dv-web-bridge/README.md
sudo install -m 0644 systemd/aor-dv-web-bridge.service /etc/systemd/system/aor-dv-web-bridge.service

sudo systemctl daemon-reload
sudo systemctl enable --now aor-dv-web-bridge
```

Or run the supplied helper after `cargo build --release`:

```bash
./systemd/install-example.sh
```

Useful commands:

```bash
sudo systemctl status aor-dv-web-bridge
sudo journalctl -u aor-dv-web-bridge -f
sudo systemctl restart aor-dv-web-bridge
```

The unit starts the application as:

```text
/opt/aor-dv-web-bridge/aor-dv-web-bridge --config /opt/aor-dv-web-bridge/config.toml
```

## GUI controls

The built-in web interface provides:

- live receiver / serial / firmware status
- large frequency display
- S-meter visualization
- frequency tuning and quick presets
- volume slider
- demodulation selection
- DMR Color Code and Slot
- NXDN RAN
- P25 NAC
- AR-DV1 / AR-DV3 TETRA Slot (AR-DV10 `TS` is intentionally disabled)
- Squelch controls
- Search / Scan / VFO Search (AR-DV10 VFO Search is disabled because `VS` has no function)
- LC event output on/off
- power on/off
- event/response console
- optional raw command console

## Design note about scan/search

The AR-DV3 documentation advises configuring search/scan data inside the receiver and letting its own engine perform the scan. The web bridge therefore starts receiver-native `SS`, `MS`, and `VS` operations rather than stepping frequencies through repeated serial `RF` commands.

## Audio

This project is currently a **control-plane bridge**. The supplied AOR command lists describe serial control/status but not browser audio transport. Browser listening should use a separate audio path such as receiver audio output → USB sound card/ALSA → Rust → WebRTC/Opus.

## Web GUI 功能（擴充版）

目前 Web GUI 已加入：

- VFO A / B / Z 切換
- 頻率、Frequency Step、Step Adjust
- FM / AM / USB / LSB / CW / D-STAR / D-CR/NXDN / P25 / DMR
- TETRA T-DM on AR-DV1 / AR-DV3 / AR-DV10; T-TC on AR-DV1 / AR-DV3
- IF Bandwidth selector、AGC
- Audio Gain、Noise Squelch
- DMR Color Code / Slot、NXDN RAN、P25 NAC、DV3 TETRA Slot
- Memory Channel：MA 讀取、MR 切換、MX 寫入、MQ 刪除
- **Memory Bank 列表化**：`MAxx` 一次載入 50 channels，以表格顯示並可直接跳到編輯/接收
- Search Bank：SR 讀取、SE 寫入、SS 啟動、SX 刪除
- **Search Bank 列表化**：後端依序 `SR00`～`SR39` 並彙整 40 banks 表格
- Memory Scan `MS`、VFO Search `VS`
- `RX` 狀態解析與 `LC1` squelch-open event
- 即時顯示 VFO / receive mode / bank / channel / step / S-meter / squelch
- DMR/NXDN/P25/TETRA 目前設定與接收到的代碼欄位
- **AR-DV10 支援**：`WI` 自動辨識、1300 MHz 上限、DV10 Noise Squelch 0–39、停用無功能的 `AG` / `TS` / `VS`
- **TETRA GSSI（AR-DV1 / AR-DV3 / AR-DV10 PRO）**：Start/Stop、SINGLE/MULTI、DV10 Home Frequency、Bookmarks、GSSI List 的讀取/新增/刪除/清空
- GSSI activation key 不提供 GUI 欄位，避免 15 位 key 出現在 WebSocket/Serial log；如確有需要可在受控環境使用 Raw command

AR-DV3 的 scan/search 仍依原廠建議使用接收機內部引擎執行；Web UI 不會逐頻率用 `RF` + `RX` 模擬掃描。

### WebSocket 新增操作範例

```json
{"op":"select_vfo","vfo":"A"}
{"op":"set_step","khz":12.5}
{"op":"set_step_adjust","khz":0}
{"op":"set_if_bandwidth","value":3}
{"op":"set_agc","value":0}
```

Memory：

```json
{"op":"read_memory","bank":0,"channel":1}
{"op":"select_memory","bank":0,"channel":1}
{"op":"delete_memory","bank":0,"channel":1}
```

Search Bank：

```json
{"op":"read_search_bank","bank":0}
{"op":"start_search","bank":0}
{"op":"delete_search_bank","bank":0}
```


## Manual Serial lifecycle WebSocket API

The HTTP/WebSocket service and the receiver serial connection are independent. `GET /healthz` stays HTTP 200 even when no receiver is connected.

```json
{"op":"connect_serial","path":"/dev/ttyUSB0","baud":115200}
{"op":"disconnect_serial"}
```

If `path`/`baud` are omitted, the current configured/default values are used. Commands sent while disconnected return an explicit error instead of causing the daemon to probe/reconnect in the background.

List operations:

```json
{"op":"list_memory_bank","bank":0}
{"op":"list_search_banks"}
```

`list_memory_bank` maps to the receiver's `MAbb` multi-line response (50 channels). `list_search_banks` is an application-level aggregation because the supplied command lists expose `SRbb` per bank rather than one command for all banks.

## UI 0.3.0 / 更新部署注意

Web UI 使用 `include_str!("../static/index.html")` 編譯進執行檔，因此修改或替換 `static/index.html` 後，**必須重新編譯並重新安裝執行檔**。只更新專案目錄中的 HTML 不會改變正在由 systemd 執行的 `/opt/aor-dv-web-bridge/aor-dv-web-bridge`。

建議更新流程：

```bash
cargo build --release --locked
sudo systemctl stop aor-dv-web-bridge
sudo install -m 0755 target/release/aor-dv-web-bridge /opt/aor-dv-web-bridge/aor-dv-web-bridge
sudo systemctl start aor-dv-web-bridge
```

或重新執行：

```bash
./systemd/install-example.sh
```

新頁面標題下方會顯示 `UI 0.3.0`，且首頁回應已設定 `Cache-Control: no-store`，方便確認是否確實跑到新版 binary。

Memory / Search UI 已改為桌面雙欄工作區：左側列表、右側 sticky editor；窄螢幕會自動改為單欄。主題提供「跟隨系統 / 淺色 / 深色」，選擇會儲存在瀏覽器 localStorage。


## Memory 批次編輯

載入一個 Memory Bank 後，可直接在左側 50-channel 表格修改 Frequency、Step、Mode、Pass、Protect 與 Title。前端只把與載入快照不同的列標記為 Dirty；按「套用變更」後，以單一 WebSocket `batch_write_memory` 請求送到 Rust，Rust 再依序執行必要的 `MX` 指令。

```json
{
  "op": "batch_write_memory",
  "bank": 0,
  "commit": true,
  "entries": [
    {
      "channel": 1,
      "pass": false,
      "frequency_mhz": 145.5,
      "step_khz": 12.5,
      "step_adjust_khz": 0,
      "mode": "fm",
      "protect": false,
      "title": "LOCAL"
    }
  ]
}
```

`commit=true` 時，至少一筆寫入完成後會追加 `MM3`，用於將最後頻道/Memory/Search 資料寫入；若正在除錯或不希望額外 commit，可在 GUI 取消勾選。


## UI 0.5.0 — CSV 匯入 / 匯出與 Excel 批次貼上

Memory Bank 頁面新增：

- 匯出目前已載入的 50-channel Bank 為 UTF-8 CSV（含 BOM，方便 Excel 開啟）。
- 匯入 CSV。匯入只修改瀏覽器表格並標示 Dirty，不會立即寫入接收機。
- CSV 範本下載。
- 可直接從 Excel / LibreOffice Calc 複製多列後貼入。
- 支援三種貼上格式：
  - `Frequency, Step, Mode, Title`
  - `Frequency, Step, Adjust, Mode, Pass, Protect, Title`
  - `Channel, Frequency, Step, Adjust, Mode, Pass, Protect, Title`
- 匯入 / 貼上完成後，仍由既有 `batch_write_memory` Diff 流程只送實際變更的 `MX`，並可選擇最後執行 `MM3`。

CSV 標準欄位：

```csv
channel,frequency_mhz,step_khz,step_adjust_khz,mode,pass,protect,title
0,145.50000,12.5,0,fm,0,0,LOCAL
1,145.52500,12.5,0,fm,0,0,LOCAL2
2,433.50000,25,0,dmr,0,0,DMR01
```

支援常用模式名稱：`fm`, `am`, `usb`, `lsb`, `cw`, `dmr`, `p25`, `nxdn` / `dcr_nxdn`, `tetra` / `tetra_dm`。


## UI 0.6.0：Search Bank 批次管理與 Memory Bank 工具

### Search Bank CSV / Excel / 批次編輯

Search Bank 00–39 現在可直接在列表修改 Lower / Upper / Step / Mode / AU / Protect / Title。
變更列會標記為 Dirty，按「套用變更」後，瀏覽器只送一個 `batch_write_search_banks` WebSocket request，Rust 再依序送出必要的 `SEbb ...` 指令。

CSV 欄位：

```text
bank,lower_mhz,upper_mhz,step_khz,step_adjust_khz,mode,auto_frequency,protect,title
```

匯入 CSV 或從 Excel 貼上都只先修改網頁表格，不會立即寫入接收機。

### Memory Bank 完整複製

Web GUI 的 Memory Bank 工具可將來源 Bank 完整複製到另一個 Bank。後端流程：

```text
MAss
  -> Registered channel: MXttcc ...
  -> Empty channel:      MQttcc
  -> optional MM3
```

`ss` 是來源 Bank，`tt` 是目標 Bank。目標 Bank 既有但來源為 Empty 的 channel 也會被清除，因此是「鏡像複製」而不是只追加資料。

WebSocket：

```json
{"op":"copy_memory_bank","source_bank":0,"target_bank":1,"commit":true}
```

### Memory Channel 區段清除

可指定同一 Bank 中的起訖 channel，例如 CH10–CH25，Rust 依序送 `MQbbcc`。已經是 Empty 的 channel（設備回 result code 30）視為清除成功。

```json
{"op":"clear_memory_range","bank":0,"start_channel":10,"end_channel":25,"commit":true}
```

### Search Bank 批次寫入 WebSocket

```json
{
  "op":"batch_write_search_banks",
  "entries":[
    {
      "bank":0,
      "lower_mhz":144.0,
      "upper_mhz":146.0,
      "step_khz":12.5,
      "step_adjust_khz":0,
      "mode":"fm",
      "auto_frequency":false,
      "protect":false,
      "title":"VHF"
    }
  ]
}
```


## AR-DV10 compatibility notes

The AR-DV10 command summary is largely compatible with AR-DV1 but not identical. UI 0.9.0 applies explicit capability checks instead of blindly sending every DV1/DV3 command:

- `WI` response `AOR AR-DV10` selects the DV10 profile.
- Receive frequency limit is treated as 0.1–1300.0 MHz.
- `AG` audio gain is disabled for DV10 because the supplied summary marks it **No function**.
- DV10 `NQ` range is 0–39.
- `MD8` / T-DM is available; `MD9` / T-TC is not exposed for DV10.
- `TS` and `VS` are disabled for DV10 because the supplied summary marks them **No function**.
- Memory and Search workflows remain receiver-native (`MA/MX/MR/MS`, `SR/SE/SS`).

### TETRA GSSI API examples

```json
{"op":"gssi_start"}
{"op":"gssi_stop"}
{"op":"gssi_set_single_mode","single":false}
{"op":"gssi_set_home_frequency","mhz":390.0}
{"op":"gssi_list_bookmarks"}
{"op":"gssi_add_bookmark","group_id":"0000001234","demodulate":true,"title":"GROUP1234"}
{"op":"gssi_list_groups"}
{"op":"gssi_add_group","group_id":"0000001234","demodulate":true}
```

For AR-DV1, the supplied GSSI document requires VFO + T-TC before `TK STR`. Per the confirmed hardware behavior for this project, AR-DV3 GSSI follows AR-DV1 behavior, including automatic Home-frequency handling (no `TK HOM`). AR-DV10 additionally supports `TK HOM` for the home frequency. GSSI requires the optional receiver-side PRO activation.


## UI 0.9.0 GSSI status

- TETRA GSSI is enabled for AR-DV1, AR-DV3 and AR-DV10.
- AR-DV3 GSSI capability and Home-frequency behavior follow AR-DV1.
- The GSSI status card shows the last confirmed session state (`TK STR` / `TK STP`), SINGLE/MULTI mode, Home frequency (`AUTO` for DV1/DV3), Bookmark count and GSSI-list count.
- Bookmark and GSSI-list counts are refreshed from `TK FAA` / `TK GSA` multiline responses.
- The supplied AOR GSSI command documentation does not expose a command that returns the currently demodulated Active Group ID, so the UI intentionally displays `N/A` rather than guessing. If the receiver emits an undocumented/asynchronous Group ID line during real reception, it can be added to the parser later.

## UI 0.9.0 — SD 錄音

AR-DV1 / AR-DV3 / AR-DV10 共用接收機內建 SD 錄音控制：

- `recording_status` → `SD PST`
- `recording_start` → `SD REC`，之後再以 `SD PST` 驗證狀態
- `recording_stop` → `SD REC/`，之後再以 `SD PST` 驗證狀態
- `recording_directory` → `SD DIR`

Web GUI 新增「錄音」頁籤，可開始/停止錄音、查看 SD 狀態與列出 SD 卡檔案。
錄音檔由接收機直接寫入 SD 卡；目前版本不經 serial/WebSocket 傳輸 WAV，也不會在 Linux 主機端建立音訊檔。

AR-DV1 文件指出 `SD REC` 開始/結束錄音時可能不回 command response，因此後端使用短 timeout 後再查詢 `SD PST`，以實際 SD 狀態作為確認依據，避免將「無 ACK 但已開始錄音」誤判為失敗。

## Serial port discovery API

The Web GUI uses a cross-platform serial enumeration operation:

```json
{"op":"list_serial_ports"}
```

The response includes the platform plus discovered port names and, when available, USB manufacturer/product/VID/PID/serial-number metadata. On Windows this typically returns `COM3`, `COM4`, etc.; on Linux it returns paths such as `/dev/ttyUSB0` or `/dev/ttyACM0`. This operation only enumerates ports and does not open them.

## GitHub Actions CI

`.github/workflows/ci.yml` checks, tests and release-builds the project with Rust 1.85 on both `ubuntu-latest` and `windows-latest`, then uploads the resulting binary as a workflow artifact.

For reproducible deployments, commit `Cargo.lock` after your first successful Cargo resolution and then change deployment builds to `cargo build --release --locked`.


## Serial auto-reconnect (0.11.0)

The daemon still **does not open or validate serial at service startup**. Auto-reconnect is session-scoped:

1. User presses **Connect** in Web UI.
2. After the first successful open, automatic reconnect is armed when `serial.auto_reconnect = true`.
3. If USB/serial returns EOF, read error, or write error, the connection enters `Reconnecting…` and retries the same port/baud every `reconnect_delay_ms`.
4. When the device returns, the bridge opens it again, runs the normal bootstrap (`RE1`, `WI`, `VR`, `RX`, etc.) and emits `serial_reconnected`.
5. Pressing **Disconnect** cancels the retry loop immediately. Restarting the service also starts serial-idle again.

```toml
[serial]
path = "/dev/ttyUSB0" # Windows: COM3
baud = 115200
command_timeout_ms = 2500
auto_reconnect = true
reconnect_delay_ms = 1500
```

This behavior is intended for brief USB cable/adapter disconnects without bringing back the old behavior where service startup continuously grabs the configured serial device.

## Windows system tray controller (0.11.0)

Windows release builds now produce two executables:

- `aor-dv-web-bridge.exe` — Windows service / server.
- `aor-dv-web-bridge-tray.exe` — per-user notification-area controller. It has no console window.

Right-click the tray icon for:

- **開啟 Web 控制台**
- **啟動服務**
- **重啟服務**
- **關閉服務**
- **退出系統匣** (only exits the tray controller; it does not stop the service)

The tray app is intentionally a separate user-session process because a Windows Service runs in Session 0 and cannot reliably place an interactive notification icon in the logged-in user's tray.

`windows/install-service.ps1` copies both executables, installs/starts the service, creates a Startup-folder shortcut for the tray controller, and launches the tray app. Use `-NoTrayStartup` if you do not want the tray helper to start at login.

```powershell
cargo build --release
.\windows\install-service.ps1
```
