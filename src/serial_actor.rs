use crate::{
    config::Config,
    model::{detect_model, DeviceModel},
    protocol::{is_success_code, is_terminal_code, parse_line, DeviceState, ParsedLine},
};
use serde::Serialize;
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    sync::{broadcast, mpsc, oneshot, RwLock},
    time::{timeout, Instant},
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
}

impl SerialHandle {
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
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(ManagerRequest::Command(CommandRequest {
                command: command.into(),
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

                        bootstrap(&mut write_half, &mut line_rx, &state, &events, config.command_timeout).await;
                        if let Some(reply) = initial_reply.take() {
                            let _ = reply.send(Ok(()));
                        }

                        // Keep the top receiver status current without allowing background RX reads
                        // to race with user commands. This timer lives inside the single serial actor:
                        // any command/multiline read owns the serial stream until it completes, then
                        // the poll timer is reset and resumes after a full interval.
                        let mut status_poll = tokio::time::interval(config.status_poll_interval);
                        status_poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                        status_poll.tick().await; // consume the interval's immediate first tick

                        let broken = loop {
                            tokio::select! {
                                biased;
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
                                            let result = execute_one(&mut write_half, &mut line_rx, &state, &events, &req.command, req.timeout).await;
                                            // A foreground command/read suspends automatic RX refresh.
                                            // Restart the interval only after the command has fully completed.
                                            status_poll.reset();
                                            match result {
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
                                        Some(LineMessage::Line(line)) => { process_line(line, &state, &events, "serial_line").await; }
                                        Some(LineMessage::Error(e)) => break format!("serial read failed: {e}"),
                                        Some(LineMessage::Eof) | None => break "serial EOF".to_string(),
                                    }
                                }
                                _ = status_poll.tick(), if config.status_poll_enabled => {
                                    // `biased` gives queued foreground requests priority. Once a request
                                    // starts, this branch cannot run until its complete response (including
                                    // multiline 21/20 replies) has been consumed.
                                    let poll_timeout = config.command_timeout.min(Duration::from_millis(1_200));
                                    match execute_one_tagged(
                                        &mut write_half,
                                        &mut line_rx,
                                        &state,
                                        &events,
                                        "RX",
                                        poll_timeout,
                                        "status_update",
                                    ).await {
                                        ExecResult::Done(_) => {}
                                        ExecResult::Broken(message) => break message,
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

async fn execute_one<W>(
    write_half: &mut W,
    line_rx: &mut mpsc::Receiver<LineMessage>,
    state: &Arc<RwLock<DeviceState>>,
    events: &broadcast::Sender<SerialEvent>,
    command: &str,
    command_timeout: Duration,
) -> ExecResult
where
    W: AsyncWrite + Unpin,
{
    execute_one_tagged(write_half, line_rx, state, events, command, command_timeout, "serial_line").await
}

async fn execute_one_tagged<W>(
    write_half: &mut W,
    line_rx: &mut mpsc::Receiver<LineMessage>,
    state: &Arc<RwLock<DeviceState>>,
    events: &broadcast::Sender<SerialEvent>,
    command: &str,
    command_timeout: Duration,
    event_kind: &'static str,
) -> ExecResult
where
    W: AsyncWrite + Unpin,
{
    if let Err(e) = write_half.write_all(command.as_bytes()).await {
        return ExecResult::Broken(format!("serial write failed: {e}"));
    }
    if let Err(e) = write_half.write_all(b"\r").await {
        return ExecResult::Broken(format!("serial write failed: {e}"));
    }
    if let Err(e) = write_half.flush().await {
        return ExecResult::Broken(format!("serial flush failed: {e}"));
    }

    let deadline = Instant::now() + command_timeout;
    let mut lines = Vec::new();
    let mut terminal_code = None;

    loop {
        let now = Instant::now();
        if now >= deadline {
            let mut s = state.write().await;
            s.device_responsive = false;
            s.last_error = Some(format!("command timeout: {command}"));
            return ExecResult::Done(Err(format!("timeout waiting for response to {command}")));
        }
        let remaining = deadline - now;
        let message = match timeout(remaining, line_rx.recv()).await {
            Ok(Some(message)) => message,
            Ok(None) => return ExecResult::Broken("serial reader stopped".into()),
            Err(_) => {
                let mut s = state.write().await;
                s.device_responsive = false;
                s.last_error = Some(format!("command timeout: {command}"));
                return ExecResult::Done(Err(format!("timeout waiting for response to {command}")));
            }
        };

        match message {
            LineMessage::Line(line) => {
                let parsed = process_line(line, state, events, event_kind).await;
                match parsed.result_code {
                    Some(10 | 11) => continue,
                    Some(21) => { lines.push(parsed); continue; }
                    Some(code) if is_terminal_code(code) => {
                        terminal_code = Some(code);
                        lines.push(parsed);
                        break;
                    }
                    Some(_) => lines.push(parsed),
                    None => { lines.push(parsed); break; }
                }
            }
            LineMessage::Eof => return ExecResult::Broken("serial EOF".into()),
            LineMessage::Error(e) => return ExecResult::Broken(format!("serial read failed: {e}")),
        }
    }

    let ok = terminal_code.map(is_success_code).unwrap_or(true);
    ExecResult::Done(Ok(CommandResponse {
        command: command.to_string(),
        lines,
        terminal_code,
        ok,
    }))
}

async fn process_line(
    line: String,
    state: &Arc<RwLock<DeviceState>>,
    events: &broadcast::Sender<SerialEvent>,
    event_kind: &'static str,
) -> ParsedLine {
    let parsed = parse_line(line);
    {
        let mut s = state.write().await;
        s.apply_line(&parsed);
    }
    let _ = events.send(SerialEvent { kind: event_kind, line: Some(parsed.clone()), message: None });
    parsed
}

async fn bootstrap<W>(
    write_half: &mut W,
    line_rx: &mut mpsc::Receiver<LineMessage>,
    state: &Arc<RwLock<DeviceState>>,
    events: &broadcast::Sender<SerialEvent>,
    default_timeout: Duration,
) where
    W: AsyncWrite + Unpin,
{
    let short = default_timeout.min(Duration::from_millis(1_500));
    let re = execute_one(write_half, line_rx, state, events, "RE1", short).await;
    if !matches!(re, ExecResult::Done(Ok(_))) { return; }

    if let ExecResult::Done(Ok(resp)) = execute_one(write_half, line_rx, state, events, "WI", short).await {
        for line in resp.lines {
            let model = detect_model(&line.payload);
            if model != DeviceModel::Unknown { state.write().await.model = model; }
        }
    }
    let _ = execute_one(write_half, line_rx, state, events, "VR", short).await;
    let _ = execute_one(write_half, line_rx, state, events, "RX", short).await;
    let _ = execute_one(write_half, line_rx, state, events, "SD PST", short).await;
    let model = state.read().await.model;
    let mut commands = vec!["ST", "SH", "IF", "AC", "CC", "OT", "NC", "PC"];
    if model.supports_audio_gain() { commands.insert(0, "AG"); }
    for command in commands {
        let _ = execute_one(write_half, line_rx, state, events, command, short).await;
    }
    if model.supports_tetra_slot() {
        let _ = execute_one(write_half, line_rx, state, events, "TS", short).await;
    }
    if model.supports_gssi() {
        // DV3 GSSI behavior follows DV1: SNG is supported and Home frequency is automatic.
        let _ = execute_one(write_half, line_rx, state, events, "TK SNG", short).await;
        if model == DeviceModel::Dv10 {
            let _ = execute_one(write_half, line_rx, state, events, "TK HOM", short).await;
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
