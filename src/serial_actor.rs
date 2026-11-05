use crate::{
    config::Config,
    model::DeviceModel,
    protocol::{is_success_code, is_terminal_code, parse_line, DeviceState, ParsedLine},
};
use serde::Serialize;
use std::{
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    sync::{broadcast, mpsc, oneshot, RwLock},
    time::{timeout_at, Instant},
};
use tokio_serial::{available_ports, DataBits, FlowControl, Parity, SerialPortBuilderExt, SerialPortType, StopBits};
use tracing::{info, warn};


#[derive(Debug, Clone, Serialize)]
pub struct SerialPortDescriptor {
    pub name: String,
    pub port_type: &'static str,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub serial_number: Option<String>,
    pub vid: Option<u16>,
    pub pid: Option<u16>,
}

pub async fn list_ports() -> Result<Vec<SerialPortDescriptor>, String> {
    tokio::task::spawn_blocking(|| {
        let mut ports = available_ports().map_err(|e| format!("cannot enumerate serial ports: {e}"))?;
        ports.sort_by(|a, b| a.port_name.cmp(&b.port_name));
        Ok(ports
            .into_iter()
            .map(|port| {
                let (port_type, manufacturer, product, serial_number, vid, pid) = match port.port_type {
                    SerialPortType::UsbPort(info) => (
                        "usb",
                        info.manufacturer,
                        info.product,
                        info.serial_number,
                        Some(info.vid),
                        Some(info.pid),
                    ),
                    SerialPortType::BluetoothPort => ("bluetooth", None, None, None, None, None),
                    SerialPortType::PciPort => ("pci", None, None, None, None, None),
                    SerialPortType::Unknown => ("unknown", None, None, None, None, None),
                };
                SerialPortDescriptor {
                    name: port.port_name,
                    port_type,
                    manufacturer,
                    product,
                    serial_number,
                    vid,
                    pid,
                }
            })
            .collect())
    })
    .await
    .map_err(|e| format!("serial enumeration task failed: {e}"))?
}

#[derive(Debug, Clone, Serialize)]
pub struct SerialEvent {
    pub kind: &'static str,
    pub line: Option<ParsedLine>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CommandResponse {
    pub command: String,
    pub lines: Vec<ParsedLine>,
    pub terminal_code: Option<u8>,
    pub ok: bool,
}

struct CommandRequest {
    command: String,
    timeout: Duration,
    reply: oneshot::Sender<Result<CommandResponse, String>>,
}

enum ManagerRequest {
    Connect {
        path: Option<String>,
        baud: Option<u32>,
        reply: oneshot::Sender<Result<(), String>>,
    },
    Disconnect {
        reply: oneshot::Sender<Result<(), String>>,
    },
    Command(CommandRequest),
}

#[derive(Clone)]
pub struct SerialHandle {
    tx: mpsc::Sender<ManagerRequest>,
    events: broadcast::Sender<SerialEvent>,
    default_timeout: Duration,
    /// Number of user (non-poll) commands queued or running.
    inflight: Arc<AtomicUsize>,
    /// Unix ms of the last finished user command.
    last_user_ms: Arc<AtomicU64>,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

struct InflightGuard {
    inflight: Arc<AtomicUsize>,
    last_user_ms: Arc<AtomicU64>,
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        self.last_user_ms.store(now_ms(), Ordering::Relaxed);
        self.inflight.fetch_sub(1, Ordering::Relaxed);
    }
}

impl SerialHandle {
    /// True while a user command is queued/running or finished less than `quiet` ago.
    /// The background RX poll uses this to yield the serial line to user operations.
    pub fn user_busy(&self, quiet: Duration) -> bool {
        self.inflight.load(Ordering::Relaxed) > 0
            || now_ms().saturating_sub(self.last_user_ms.load(Ordering::Relaxed)) < quiet.as_millis() as u64
    }

    /// Background poll command: does not count as user activity.
    pub async fn execute_poll(&self, command: impl Into<String>) -> Result<CommandResponse, String> {
        self.send_command(command.into(), self.default_timeout).await
    }

    pub async fn connect(&self, path: Option<String>, baud: Option<u32>) -> Result<(), String> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(ManagerRequest::Connect { path, baud, reply: reply_tx })
            .await
            .map_err(|_| "serial manager stopped".to_string())?;
        reply_rx.await.map_err(|_| "serial manager dropped connect response".to_string())?
    }

    pub async fn disconnect(&self) -> Result<(), String> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(ManagerRequest::Disconnect { reply: reply_tx })
            .await
            .map_err(|_| "serial manager stopped".to_string())?;
        reply_rx.await.map_err(|_| "serial manager dropped disconnect response".to_string())?
    }

    pub async fn execute(&self, command: impl Into<String>) -> Result<CommandResponse, String> {
        self.execute_with_timeout(command, self.default_timeout).await
    }

    pub async fn execute_with_timeout(
        &self,
        command: impl Into<String>,
        command_timeout: Duration,
    ) -> Result<CommandResponse, String> {
        self.inflight.fetch_add(1, Ordering::Relaxed);
        let _guard = InflightGuard { inflight: self.inflight.clone(), last_user_ms: self.last_user_ms.clone() };
        self.send_command(command.into(), command_timeout).await
    }

    async fn send_command(&self, command: String, command_timeout: Duration) -> Result<CommandResponse, String> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(ManagerRequest::Command(CommandRequest {
                command,
                timeout: command_timeout,
                reply: reply_tx,
            }))
            .await
            .map_err(|_| "serial manager stopped".to_string())?;
        reply_rx
            .await
            .map_err(|_| "serial manager dropped command response".to_string())?
    }

    pub fn subscribe(&self) -> broadcast::Receiver<SerialEvent> {
        self.events.subscribe()
    }
}

enum LineMessage {
    Line(String),
    Eof,
    Error(String),
}

pub fn spawn(config: Config, state: Arc<RwLock<DeviceState>>) -> SerialHandle {
    let (tx, rx) = mpsc::channel::<ManagerRequest>(64);
    let (events, _) = broadcast::channel::<SerialEvent>(256);
    let handle = SerialHandle {
        tx,
        events: events.clone(),
        default_timeout: config.command_timeout,
        inflight: Arc::new(AtomicUsize::new(0)),
        last_user_ms: Arc::new(AtomicU64::new(0)),
    };
    tokio::spawn(serial_manager(config, state, rx, events));
    handle
}

async fn serial_manager(
    config: Config,
    state: Arc<RwLock<DeviceState>>,
    mut requests: mpsc::Receiver<ManagerRequest>,
    events: broadcast::Sender<SerialEvent>,
) {
    let mut configured_path = config.serial_path.clone();
    let mut configured_baud = config.baud;

    // Deliberately idle until the user presses Connect. Auto-reconnect is only
    // armed after a successful manual Connect and is cancelled by Disconnect.
    loop {
        let Some(request) = requests.recv().await else { return; };
        match request {
            ManagerRequest::Connect { path, baud, reply } => {
                if let Some(path) = path.filter(|p| !p.trim().is_empty()) {
                    configured_path = path;
                }
                if let Some(baud) = baud {
                    if baud == 0 {
                        let _ = reply.send(Err("baud must be greater than 0".into()));
                        continue;
                    }
                    configured_baud = baud;
                }

                let port = match open_port(&configured_path, configured_baud) {
                    Ok(port) => port,
                    Err(e) => {
                        let message = format!("cannot open {} @ {}: {e}", configured_path, configured_baud);
                        warn!(%message);
                        {
                            let mut s = state.write().await;
                            s.serial_path = configured_path.clone();
                            s.serial_baud = configured_baud;
                            s.serial_connected = false;
                            s.serial_reconnecting = false;
                            s.device_responsive = false;
                            s.last_error = Some(message.clone());
                        }
                        let _ = events.send(SerialEvent { kind: "serial_connect_failed", line: None, message: Some(message.clone()) });
                        let _ = reply.send(Err(message));
                        continue;
                    }
                };

                let mut port = Some(port);
                let mut initial_reply = Some(reply);
                let reconnect_armed = config.auto_reconnect;

                'session: loop {
                    if let Some(opened_port) = port.take() {
                        info!(path = %configured_path, baud = configured_baud, "serial port connected");
                        {
                            let mut s = state.write().await;
                            let first_connection = initial_reply.is_some();
                            if first_connection {
                                *s = DeviceState::new(configured_path.clone(), configured_baud);
                            } else {
                                s.serial_path = configured_path.clone();
                                s.serial_baud = configured_baud;
                            }
                            s.serial_connected = true;
                            s.serial_reconnecting = false;
                            s.device_responsive = false;
                            s.last_error = None;
                        }
                        let event_kind = if initial_reply.is_some() { "serial_connected" } else { "serial_reconnected" };
                        let _ = events.send(SerialEvent {
                            kind: event_kind,
                            line: None,
                            message: Some(format!("{} @ {}", configured_path, configured_baud)),
                        });

                        let (read_half, mut write_half) = tokio::io::split(opened_port);
                        let (line_tx, mut line_rx) = mpsc::channel(256);
                        let reader = tokio::spawn(reader_loop(read_half, line_tx));

                        let mut recovery = None;
                        bootstrap(&mut write_half, &mut line_rx, &mut recovery, &state, &events, config.command_timeout).await;
                        if let Some(reply) = initial_reply.take() {
                            let _ = reply.send(Ok(()));
                        }

                        let broken = loop {
                            tokio::select! {
                                maybe_req = requests.recv() => {
                                    let Some(req) = maybe_req else {
                                        reader.abort();
                                        return;
                                    };
                                    match req {
                                        ManagerRequest::Connect { reply, .. } => {
                                            let _ = reply.send(Err("serial is already connected; disconnect first".into()));
                                        }
                                        ManagerRequest::Disconnect { reply } => {
                                            reader.abort();
                                            mark_disconnected(&state, &events, None).await;
                                            let _ = reply.send(Ok(()));
                                            break 'session;
                                        }
                                        ManagerRequest::Command(req) => {
                                            match execute_one(&mut write_half, &mut line_rx, &mut recovery, &state, &events, &req.command, req.timeout).await {
                                                ExecResult::Done(result) => { let _ = req.reply.send(result); }
                                                ExecResult::Broken(message) => {
                                                    let _ = req.reply.send(Err(message.clone()));
                                                    break message;
                                                }
                                            }
                                        }
                                    }
                                }
                                msg = line_rx.recv() => {
                                    match msg {
                                        Some(LineMessage::Line(line)) => {
                                            process_idle_line(line, &state, &events, &mut recovery).await;
                                        }
                                        Some(LineMessage::Error(e)) => break format!("serial read failed: {e}"),
                                        Some(LineMessage::Eof) | None => break "serial EOF".to_string(),
                                    }
                                }
                            }
                        };
                        reader.abort();

                        if !reconnect_armed {
                            mark_disconnected(&state, &events, Some(broken)).await;
                            break 'session;
                        }
                        mark_reconnecting(&state, &events, &broken, config.reconnect_delay).await;
                    }

                    if !reconnect_armed {
                        break 'session;
                    }

                    // While waiting for the USB serial device to come back, Disconnect cancels
                    // the retry loop immediately. Connect can update the path/baud and triggers
                    // an immediate retry; ordinary commands are rejected explicitly.
                    let sleep = tokio::time::sleep(config.reconnect_delay);
                    tokio::pin!(sleep);
                    let mut retry_now = false;
                    tokio::select! {
                        _ = &mut sleep => { retry_now = true; }
                        maybe_req = requests.recv() => {
                            let Some(req) = maybe_req else { return; };
                            match req {
                                ManagerRequest::Disconnect { reply } => {
                                    mark_disconnected(&state, &events, None).await;
                                    let _ = reply.send(Ok(()));
                                    break 'session;
                                }
                                ManagerRequest::Connect { path, baud, reply } => {
                                    if let Some(path) = path.filter(|p| !p.trim().is_empty()) { configured_path = path; }
                                    if let Some(baud) = baud {
                                        if baud == 0 {
                                            let _ = reply.send(Err("baud must be greater than 0".into()));
                                            continue 'session;
                                        }
                                        configured_baud = baud;
                                    }
                                    let _ = reply.send(Ok(()));
                                    retry_now = true;
                                }
                                ManagerRequest::Command(req) => {
                                    let _ = req.reply.send(Err("serial is reconnecting; wait for the receiver to return or press Disconnect".into()));
                                }
                            }
                        }
                    }
                    if !retry_now { continue 'session; }

                    match open_port(&configured_path, configured_baud) {
                        Ok(reopened) => {
                            port = Some(reopened);
                        }
                        Err(e) => {
                            let message = format!("reconnect failed {} @ {}: {e}", configured_path, configured_baud);
                            warn!(%message);
                            mark_reconnecting(&state, &events, &message, config.reconnect_delay).await;
                        }
                    }
                }
            }
            ManagerRequest::Disconnect { reply } => {
                // Idempotent disconnect makes debug UI easier to use and does not arm reconnect.
                mark_disconnected(&state, &events, None).await;
                let _ = reply.send(Ok(()));
            }
            ManagerRequest::Command(req) => {
                let _ = req.reply.send(Err("serial is disconnected; press Connect in the Web GUI first".into()));
            }
        }
    }
}

fn open_port(path: &str, baud: u32) -> Result<tokio_serial::SerialStream, tokio_serial::Error> {
    tokio_serial::new(path, baud)
        .data_bits(DataBits::Eight)
        .stop_bits(StopBits::One)
        .parity(Parity::None)
        .flow_control(FlowControl::None)
        .open_native_async()
}

async fn reader_loop<R>(read_half: R, line_tx: mpsc::Sender<LineMessage>)
where
    R: AsyncRead + Unpin + Send + 'static,
{
    let mut reader = BufReader::new(read_half);
    loop {
        let mut buffer = Vec::with_capacity(256);
        match reader.read_until(b'\n', &mut buffer).await {
            Ok(0) => {
                let _ = line_tx.send(LineMessage::Eof).await;
                return;
            }
            Ok(_) => {
                let line = String::from_utf8_lossy(&buffer)
                    .trim_end_matches(|c| c == '\r' || c == '\n')
                    .to_string();
                if !line.is_empty() && line_tx.send(LineMessage::Line(line)).await.is_err() {
                    return;
                }
            }
            Err(e) => {
                let _ = line_tx.send(LineMessage::Error(e.to_string())).await;
                return;
            }
        }
    }
}

enum ExecResult {
    Done(Result<CommandResponse, String>),
    Broken(String),
}

#[derive(Clone, Copy)]
struct Recovery {
    probe: &'static str,
    sent: bool,
}

impl Recovery {
    fn after(command: &str) -> Self {
        // A reply to the old command must not also identify the new probe.
        let probe = if command.starts_with("VR") { "RX" } else { "VR" };
        Self { probe, sent: false }
    }

    fn matches(self, line: &ParsedLine) -> bool {
        self.sent && line.result_code == Some(20) && match self.probe {
            "RX" => line.payload.starts_with("RX "),
            _ => line.payload.strip_prefix("VR").is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit())),
        }
    }
}

async fn write_command<W: AsyncWrite + Unpin>(writer: &mut W, command: &str) -> Result<(), String> {
    writer.write_all(command.as_bytes()).await.map_err(|e| format!("serial write failed: {e}"))?;
    writer.write_all(b"\r").await.map_err(|e| format!("serial write failed: {e}"))?;
    writer.flush().await.map_err(|e| format!("serial flush failed: {e}"))
}

async fn execute_one<W>(
    write_half: &mut W,
    line_rx: &mut mpsc::Receiver<LineMessage>,
    recovery: &mut Option<Recovery>,
    state: &Arc<RwLock<DeviceState>>,
    events: &broadcast::Sender<SerialEvent>,
    command: &str,
    command_timeout: Duration,
) -> ExecResult
where
    W: AsyncWrite + Unpin,
{
    // A timed-out command may never reply, or may return a bare 20 late.
    // Place an identifiable read-only query after it on the ordered serial
    // stream. Only its own status-bearing terminal response restores sync.
    if let Some(sync) = recovery {
        let deadline = Instant::now() + command_timeout;
        if !sync.sent {
            if let Err(e) = write_command(write_half, sync.probe).await {
                return ExecResult::Broken(e);
            }
            sync.sent = true;
        }
        loop {
            if Instant::now() >= deadline { break; }
            match timeout_at(deadline, line_rx.recv()).await {
                Ok(Some(LineMessage::Line(line))) => {
                    let parsed = process_line(line, state, events).await;
                    if sync.matches(&parsed) {
                        let fulfilled = command == sync.probe;
                        *recovery = None;
                        if fulfilled {
                            return ExecResult::Done(Ok(CommandResponse {
                                command: command.into(), terminal_code: Some(20), ok: true, lines: vec![parsed],
                            }));
                        }
                        break;
                    }
                }
                Ok(Some(LineMessage::Error(e))) => return ExecResult::Broken(format!("serial read failed: {e}")),
                Ok(Some(LineMessage::Eof)) | Ok(None) => return ExecResult::Broken("serial EOF".into()),
                Err(_) => break,
            }
        }
        if recovery.is_some() {
            return ExecResult::Done(Err("command not sent: waiting for receiver to resynchronize; reconnect if it stays silent".into()));
        }
    }

    let deadline = Instant::now() + command_timeout;
    if let Err(e) = write_command(write_half, command).await {
        return ExecResult::Broken(e);
    }
    let mut lines = Vec::new();

    loop {
        if Instant::now() >= deadline {
            break;
        }
        let message = match timeout_at(deadline, line_rx.recv()).await {
            Ok(Some(message)) => message,
            Ok(None) => return ExecResult::Broken("serial reader stopped".into()),
            Err(_) => break,
        };

        match message {
            LineMessage::Line(line) => {
                let parsed = process_line(line, state, events).await;
                match parsed.result_code {
                    Some(10 | 11) => continue,
                    Some(21) => { lines.push(parsed); continue; }
                    Some(code) if is_terminal_code(code) => {
                        lines.push(parsed);
                        return ExecResult::Done(Ok(CommandResponse {
                            command: command.to_string(), lines, terminal_code: Some(code), ok: is_success_code(code),
                        }));
                    }
                    Some(_) => lines.push(parsed),
                    None => {
                        lines.push(parsed);
                        return ExecResult::Done(Ok(CommandResponse {
                            command: command.to_string(), lines, terminal_code: None, ok: true,
                        }));
                    }
                }
            }
            LineMessage::Eof => return ExecResult::Broken("serial EOF".into()),
            LineMessage::Error(e) => return ExecResult::Broken(format!("serial read failed: {e}")),
        }
    }

    *recovery = Some(Recovery::after(command));
    let mut s = state.write().await;
    s.device_responsive = false;
    s.last_error = Some(format!("command timeout: {command}"));
    ExecResult::Done(Err(format!("timeout waiting for response to {command}")))
}

async fn process_idle_line(
    line: String,
    state: &Arc<RwLock<DeviceState>>,
    events: &broadcast::Sender<SerialEvent>,
    recovery: &mut Option<Recovery>,
) {
    let parsed = process_line(line, state, events).await;
    if recovery.is_some_and(|sync| sync.matches(&parsed)) {
        *recovery = None;
    }
}

async fn process_line(
    line: String,
    state: &Arc<RwLock<DeviceState>>,
    events: &broadcast::Sender<SerialEvent>,
) -> ParsedLine {
    let parsed = parse_line(line);
    {
        let mut s = state.write().await;
        s.apply_line(&parsed);
    }
    let _ = events.send(SerialEvent { kind: "serial_line", line: Some(parsed.clone()), message: None });
    parsed
}

async fn bootstrap<W>(
    write_half: &mut W,
    line_rx: &mut mpsc::Receiver<LineMessage>,
    recovery: &mut Option<Recovery>,
    state: &Arc<RwLock<DeviceState>>,
    events: &broadcast::Sender<SerialEvent>,
    default_timeout: Duration,
) where
    W: AsyncWrite + Unpin,
{
    let short = default_timeout.min(Duration::from_millis(1_500));
    let re = execute_one(write_half, line_rx, recovery, state, events, "RE1", short).await;
    if !matches!(re, ExecResult::Done(Ok(_))) { return; }
    for command in ["WI", "VR", "RX", "SD PST"] {
        let result = execute_one(write_half, line_rx, recovery, state, events, command, short).await;
        if matches!(result, ExecResult::Broken(_)) || recovery.is_some_and(|r| r.sent) {
            return;
        }
    }
    let model = state.read().await.model;
    let mut commands = vec!["ST", "SH", "IF", "AC", "CC", "OT", "NC", "PC"];
    if model.supports_audio_gain() { commands.insert(0, "AG"); }
    if model.supports_tetra_slot() { commands.push("TS"); }
    if model.supports_gssi() {
        commands.push("TK SNG");
        if model == DeviceModel::Dv10 { commands.push("TK HOM"); }
    }
    for command in commands {
        let result = execute_one(write_half, line_rx, recovery, state, events, command, short).await;
        if matches!(result, ExecResult::Broken(_)) || recovery.is_some_and(|r| r.sent) {
            return;
        }
    }
}

async fn mark_reconnecting(
    state: &Arc<RwLock<DeviceState>>,
    events: &broadcast::Sender<SerialEvent>,
    message: &str,
    delay: Duration,
) {
    {
        let mut s = state.write().await;
        s.serial_connected = false;
        s.serial_reconnecting = true;
        s.device_responsive = false;
        s.last_error = Some(message.to_string());
    }
    let _ = events.send(SerialEvent {
        kind: "serial_reconnecting",
        line: None,
        message: Some(format!("{message}; retry in {} ms", delay.as_millis())),
    });
}

async fn mark_disconnected(
    state: &Arc<RwLock<DeviceState>>,
    events: &broadcast::Sender<SerialEvent>,
    message: Option<String>,
) {
    {
        let mut s = state.write().await;
        s.serial_connected = false;
        s.serial_reconnecting = false;
        s.device_responsive = false;
        if let Some(message) = &message { s.last_error = Some(message.clone()); }
    }
    let _ = events.send(SerialEvent {
        kind: "serial_disconnected",
        line: None,
        message,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn timed_out_reply_cannot_confirm_the_next_command() {
        let state = Arc::new(RwLock::new(DeviceState::new("mock".into(), 115_200)));
        let (events, _) = broadcast::channel(8);
        let (tx, mut rx) = mpsc::channel(8);
        let mut written = Vec::new();
        let mut recovery = None;
        let result = execute_one(&mut written, &mut rx, &mut recovery, &state, &events, "RX", Duration::ZERO).await;
        assert!(matches!(result, ExecResult::Done(Err(_))));

        for line in ["20RX VFA RF0433.12500", "20", "10VR1.0", "21VR1.0"] {
            tx.send(LineMessage::Line(line.into())).await.unwrap();
        }
        for _ in 0..2 {
            let result = execute_one(&mut written, &mut rx, &mut recovery, &state, &events, "RF0145.50000", Duration::from_millis(1)).await;
            assert!(matches!(result, ExecResult::Done(Err(_))));
            assert_eq!(written, b"RX\rVR\r");
        }
        process_idle_line("20VR1.0".into(), &state, &events, &mut recovery).await;
        assert!(recovery.is_none());
        tx.send(LineMessage::Line("40".into())).await.unwrap();
        let result = execute_one(&mut written, &mut rx, &mut recovery, &state, &events, "RF0145.50000", Duration::from_secs(1)).await;
        assert!(matches!(result, ExecResult::Done(Ok(resp)) if !resp.ok && resp.terminal_code == Some(40)));
        assert_eq!(written, b"RX\rVR\rRF0145.50000\r");
    }

    #[tokio::test]
    async fn bootstrap_resumes_queries_after_a_recoverable_timeout() {
        use tokio::io::{AsyncBufReadExt, BufReader};

        let state = Arc::new(RwLock::new(DeviceState::new("mock".into(), 115_200)));
        let (events, _) = broadcast::channel(8);
        let (tx, mut rx) = mpsc::channel(8);
        let (mut host, radio) = tokio::io::duplex(128);
        let device = tokio::spawn(async move {
            let mut commands = Vec::new();
            let mut reader = BufReader::new(radio);
            let mut data = Vec::new();
            while reader.read_until(b'\r', &mut data).await.unwrap() > 0 {
                let cmd = String::from_utf8(std::mem::take(&mut data)).unwrap();
                let cmd = cmd.trim_end().to_string();
                let response = match cmd.as_str() {
                    "ST" => None,
                    "VR" => Some("20VR2504A"),
                    _ => Some("20"),
                };
                if let Some(line) = response { tx.send(LineMessage::Line(line.into())).await.unwrap(); }
                commands.push(cmd);
            }
            commands
        });

        let mut recovery = None;
        bootstrap(&mut host, &mut rx, &mut recovery, &state, &events, Duration::from_millis(80)).await;
        drop(host);
        let commands = device.await.unwrap();
        assert!(commands.windows(3).any(|c| c == ["ST", "VR", "SH"]));
        assert_eq!(commands.last().map(String::as_str), Some("PC"));
        assert!(recovery.is_none());
    }

    #[tokio::test]
    async fn timed_out_version_query_requires_a_different_probe() {
        let state = Arc::new(RwLock::new(DeviceState::new("mock".into(), 115_200)));
        let (events, _) = broadcast::channel(8);
        let (tx, mut rx) = mpsc::channel(8);
        let mut written = Vec::new();
        let mut recovery = None;
        let result = execute_one(&mut written, &mut rx, &mut recovery, &state, &events, "VR", Duration::ZERO).await;
        assert!(matches!(result, ExecResult::Done(Err(_))));
        for line in ["20VR2504A", "10RX VFA", "20RX VFA RF0145.50000"] {
            tx.send(LineMessage::Line(line.into())).await.unwrap();
        }
        let result = execute_one(&mut written, &mut rx, &mut recovery, &state, &events, "RX", Duration::from_secs(1)).await;
        assert!(matches!(result, ExecResult::Done(Ok(resp)) if resp.ok && resp.lines[0].raw == "20RX VFA RF0145.50000"));
        assert_eq!(written, b"VR\rRX\r");
    }

    #[tokio::test]
    async fn missing_recording_ack_recovers_with_a_matching_status_response() {
        for action in ["SD REC", "SD REC/"] {
            let state = Arc::new(RwLock::new(DeviceState::new("mock".into(), 115_200)));
            let (events, _) = broadcast::channel(8);
            let (tx, mut rx) = mpsc::channel(8);
            let mut written = Vec::new();
            let mut recovery = None;
            let result = execute_one(&mut written, &mut rx, &mut recovery, &state, &events, action, Duration::ZERO).await;
            assert!(matches!(result, ExecResult::Done(Err(_))));
            for line in ["20", "20SD PST0", "10SD PST0", "20VR2504A", "20SD PST1"] {
                tx.send(LineMessage::Line(line.into())).await.unwrap();
            }
            let result = execute_one(&mut written, &mut rx, &mut recovery, &state, &events, "SD PST", Duration::from_secs(1)).await;
            assert!(matches!(result, ExecResult::Done(Ok(resp)) if resp.ok && resp.lines.len() == 1 && resp.lines[0].raw == "20SD PST1"));
            assert!(recovery.is_none());
            assert_eq!(written, format!("{action}\rVR\rSD PST\r").as_bytes());
        }
    }
}
