use crate::{
    commands::{
        bank_command, memory_address, select_vfo, set_agc, set_audio_gain, set_dmr_color_code,
        set_dmr_slot, set_frequency, set_if_bandwidth, set_noise_squelch, set_nxdn_ran,
        set_p25_nac, set_step, set_step_adjust, set_tetra_slot, validate_raw,
        write_memory_command, write_search_bank_command, DemodMode, SquelchMode,
        gssi_start, gssi_stop, gssi_screen, gssi_single_mode, gssi_read_single_mode,
        gssi_home_frequency, gssi_read_home_frequency, gssi_list_bookmarks, gssi_list_groups,
        gssi_add_bookmark, gssi_remove_bookmark, gssi_clear_bookmarks, gssi_add_group,
        gssi_remove_group, gssi_clear_groups,
    },
    protocol::DeviceState,
    serial_actor::{self, CommandResponse, SerialHandle},
};
use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
use tokio::sync::RwLock;
use tracing::warn;

#[derive(Clone)]
pub struct WsContext {
    pub serial: SerialHandle,
    pub state: Arc<RwLock<DeviceState>>,
    pub allow_raw: bool,
    pub ws_token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MemoryBatchEntry {
    channel: u8,
    pass: bool,
    frequency_mhz: f64,
    step_khz: f64,
    step_adjust_khz: f64,
    mode: DemodMode,
    protect: bool,
    title: String,
}

#[derive(Debug, Deserialize)]
struct SearchBatchEntry {
    bank: u8,
    lower_mhz: f64,
    upper_mhz: f64,
    step_khz: f64,
    step_adjust_khz: f64,
    mode: DemodMode,
    auto_frequency: bool,
    protect: bool,
    title: String,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum WsRequest {
    Auth { token: String },
    GetState { id: Option<String> },
    ListSerialPorts { id: Option<String> },
    ConnectSerial { id: Option<String>, path: Option<String>, baud: Option<u32> },
    DisconnectSerial { id: Option<String> },
    Identify { id: Option<String> },
    GetStatus { id: Option<String> },
    RecordingStatus { id: Option<String> },
    RecordingStart { id: Option<String> },
    RecordingStop { id: Option<String> },
    RecordingDirectory { id: Option<String> },
    SetFrequency { id: Option<String>, mhz: f64 },
    SelectVfo { id: Option<String>, vfo: String },
    SetStep { id: Option<String>, khz: f64 },
    SetStepAdjust { id: Option<String>, khz: f64 },
    SetIfBandwidth { id: Option<String>, value: u8 },
    SetAgc { id: Option<String>, value: u8 },
    SetAudioGain { id: Option<String>, value: u8 },
    SetMode { id: Option<String>, mode: DemodMode },
    SetSquelchMode { id: Option<String>, mode: SquelchMode },
    SetNoiseSquelch { id: Option<String>, value: u8 },
    SetDmrColorCode { id: Option<String>, value: u8 },
    SetDmrSlot { id: Option<String>, value: u8 },
    SetNxdnRan { id: Option<String>, value: u8 },
    SetP25Nac { id: Option<String>, value: String },
    SetTetraSlot { id: Option<String>, value: u8 },
    SetRxEventOutput { id: Option<String>, enabled: bool },
    GssiStart { id: Option<String> },
    GssiStop { id: Option<String> },
    GssiScreen { id: Option<String>, screen: String },
    GssiSetSingleMode { id: Option<String>, single: bool },
    GssiGetSingleMode { id: Option<String> },
    GssiSetHomeFrequency { id: Option<String>, mhz: f64 },
    GssiGetHomeFrequency { id: Option<String> },
    GssiListBookmarks { id: Option<String> },
    GssiAddBookmark { id: Option<String>, group_id: String, demodulate: bool, title: String },
    GssiRemoveBookmark { id: Option<String>, index: u8 },
    GssiClearBookmarks { id: Option<String> },
    GssiListGroups { id: Option<String> },
    GssiAddGroup { id: Option<String>, group_id: String, demodulate: bool },
    GssiRemoveGroup { id: Option<String>, index: u16 },
    GssiClearGroups { id: Option<String> },
    ReadMemory { id: Option<String>, bank: u8, channel: u8 },
    ListMemoryBank { id: Option<String>, bank: u8 },
    SelectMemory { id: Option<String>, bank: u8, channel: u8 },
    WriteMemory { id: Option<String>, bank: u8, channel: u8, pass: bool, frequency_mhz: f64, step_khz: f64, step_adjust_khz: f64, mode: DemodMode, protect: bool, title: String },
    BatchWriteMemory { id: Option<String>, bank: u8, entries: Vec<MemoryBatchEntry>, commit: bool },
    CopyMemoryBank { id: Option<String>, source_bank: u8, target_bank: u8, commit: bool },
    ClearMemoryRange { id: Option<String>, bank: u8, start_channel: u8, end_channel: u8, commit: bool },
    DeleteMemory { id: Option<String>, bank: u8, channel: u8 },
    ReadSearchBank { id: Option<String>, bank: u8 },
    ListSearchBanks { id: Option<String> },
    WriteSearchBank { id: Option<String>, bank: u8, lower_mhz: f64, upper_mhz: f64, step_khz: f64, step_adjust_khz: f64, mode: DemodMode, auto_frequency: bool, protect: bool, title: String },
    BatchWriteSearchBanks { id: Option<String>, entries: Vec<SearchBatchEntry> },
    DeleteSearchBank { id: Option<String>, bank: u8 },
    StartSearch { id: Option<String>, bank: u8 },
    StartScan { id: Option<String>, bank: u8 },
    StartVfoSearch { id: Option<String> },
    Previous { id: Option<String> },
    Next { id: Option<String> },
    PowerOn { id: Option<String> },
    PowerOff { id: Option<String> },
    Raw { id: Option<String>, command: String },
}

pub async fn handle_socket(mut socket: WebSocket, ctx: WsContext) {
    if ctx.ws_token.is_some() {
        if send_json(&mut socket, &json!({"type":"auth_required"})).await.is_err() {
            return;
        }
        let auth = tokio::time::timeout(Duration::from_secs(10), socket.recv()).await;
        let authenticated = match auth {
            Ok(Some(Ok(Message::Text(text)))) => {
                match serde_json::from_str::<WsRequest>(&text) {
                    Ok(WsRequest::Auth { token }) => ctx.ws_token.as_deref() == Some(token.as_str()),
                    _ => false,
                }
            }
            _ => false,
        };
        if !authenticated {
            let _ = send_json(&mut socket, &json!({"type":"error","message":"authentication failed"})).await;
            let _ = socket.close().await;
            return;
        }
    }

    let state = ctx.state.read().await.clone();
    if send_json(
        &mut socket,
        &json!({"type":"hello","state":state,"raw_enabled":ctx.allow_raw}),
    )
    .await
    .is_err()
    {
        return;
    }

    let mut events = ctx.serial.subscribe();
    let (mut ws_tx, mut ws_rx) = socket.split();

    loop {
        tokio::select! {
            incoming = ws_rx.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let reply = match serde_json::from_str::<WsRequest>(&text) {
                            Ok(WsRequest::Auth { .. }) => json!({"type":"error","message":"already authenticated"}),
                            Ok(req) => process_request(req, &ctx).await,
                            Err(e) => json!({"type":"error","message":format!("invalid request: {e}")}),
                        };
                        if ws_tx.send(Message::Text(reply.to_string().into())).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Ping(data))) => {
                        if ws_tx.send(Message::Pong(data)).await.is_err() { break; }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(e)) => {
                        warn!("websocket receive error: {e}");
                        break;
                    }
                    _ => {}
                }
            }
            event = events.recv() => {
                match event {
                    Ok(event) => {
                        let state = ctx.state.read().await.clone();
                        let msg = json!({"type":"device_event","event":event,"state":state});
                        if ws_tx.send(Message::Text(msg.to_string().into())).await.is_err() { break; }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                        let msg = json!({"type":"warning","message":format!("event stream lagged; skipped {skipped} events")});
                        if ws_tx.send(Message::Text(msg.to_string().into())).await.is_err() { break; }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }
}

async fn process_request(req: WsRequest, ctx: &WsContext) -> Value {
    match req {
        WsRequest::GetState { id } => state_reply(id, ctx).await,
        WsRequest::ListSerialPorts { id } => {
            match serial_actor::list_ports().await {
                Ok(ports) => json!({
                    "type":"serial_ports_result",
                    "id":id,
                    "platform":std::env::consts::OS,
                    "ports":ports
                }),
                Err(e) => error_reply(id, e),
            }
        }
        WsRequest::ConnectSerial { id, path, baud } => {
            match ctx.serial.connect(path, baud).await {
                Ok(()) => {
                    let state = ctx.state.read().await.clone();
                    json!({"type":"serial_connect_result","id":id,"ok":true,"state":state})
                }
                Err(e) => error_reply(id, e),
            }
        }
        WsRequest::DisconnectSerial { id } => {
            match ctx.serial.disconnect().await {
                Ok(()) => {
                    let state = ctx.state.read().await.clone();
                    json!({"type":"serial_disconnect_result","id":id,"ok":true,"state":state})
                }
                Err(e) => error_reply(id, e),
            }
        }
        WsRequest::Identify { id } => {
            let mut all = Vec::new();
            for command in ["RE1", "WI", "VR"] {
                match ctx.serial.execute(command).await {
                    Ok(resp) => all.push(resp),
                    Err(e) => return error_reply(id, e),
                }
            }
            let state = ctx.state.read().await.clone();
            json!({"type":"identify_result","id":id,"responses":all,"state":state})
        }
        WsRequest::GetStatus { id } => execute_reply(id, "RX".into(), ctx).await,
        WsRequest::RecordingStatus { id } => execute_reply(id, "SD PST".into(), ctx).await,
        WsRequest::RecordingStart { id } => recording_action_reply(id, "SD REC", true, ctx).await,
        WsRequest::RecordingStop { id } => recording_action_reply(id, "SD REC/", false, ctx).await,
        WsRequest::RecordingDirectory { id } => {
            match ctx.serial.execute("SD DIR").await {
                Ok(response) => {
                    let state = ctx.state.read().await.clone();
                    json!({"type":"recording_directory_result","id":id,"response":response,"state":state})
                }
                Err(e) => error_reply(id, e),
            }
        }
        WsRequest::SetFrequency { id, mhz } => {
            let model = ctx.state.read().await.model;
            match set_frequency(mhz, model) {
                Ok(command) => match execute_command(command, ctx).await {
                    Ok(resp) => {
                        // RF only returns a bare ack; re-read RX so squelch/S-meter/mode
                        // reflect the new frequency instead of staying stuck on stale values.
                        if resp.ok {
                            let _ = ctx.serial.execute("RX").await;
                        }
                        command_reply(id, resp, ctx).await
                    }
                    Err(e) => error_reply(id, e),
                },
                Err(e) => error_reply(id, e),
            }
        }
        WsRequest::SelectVfo { id, vfo } => from_builder(id, select_vfo(&vfo), ctx).await,
        WsRequest::SetStep { id, khz } => from_builder(id, set_step(khz), ctx).await,
        WsRequest::SetStepAdjust { id, khz } => from_builder(id, set_step_adjust(khz), ctx).await,
        WsRequest::SetIfBandwidth { id, value } => from_builder(id, set_if_bandwidth(value), ctx).await,
        WsRequest::SetAgc { id, value } => from_builder(id, set_agc(value), ctx).await,
        WsRequest::SetAudioGain { id, value } => {
            let model = ctx.state.read().await.model;
            from_builder(id, set_audio_gain(value, model), ctx).await
        },
        WsRequest::SetMode { id, mode } => {
            let model = ctx.state.read().await.model;
            from_builder(id, mode.command(model), ctx).await
        }
        WsRequest::SetSquelchMode { id, mode } => execute_reply(id, mode.command().into(), ctx).await,
        WsRequest::SetNoiseSquelch { id, value } => { let m = ctx.state.read().await.model; from_builder(id, set_noise_squelch(value, m), ctx).await },
        WsRequest::SetDmrColorCode { id, value } => from_builder(id, set_dmr_color_code(value), ctx).await,
        WsRequest::SetDmrSlot { id, value } => from_builder(id, set_dmr_slot(value), ctx).await,
        WsRequest::SetNxdnRan { id, value } => from_builder(id, set_nxdn_ran(value), ctx).await,
        WsRequest::SetP25Nac { id, value } => from_builder(id, set_p25_nac(&value), ctx).await,
        WsRequest::SetTetraSlot { id, value } => {
            let model = ctx.state.read().await.model;
            from_builder(id, set_tetra_slot(value, model), ctx).await
        }
        WsRequest::SetRxEventOutput { id, enabled } => {
            execute_reply(id, if enabled { "LC1" } else { "LC0" }.into(), ctx).await
        }
        WsRequest::GssiStart { id } => {
            let m = ctx.state.read().await.model;
            match gssi_start(m) {
                Ok(command) => match execute_command(command, ctx).await {
                    Ok(resp) => {
                        if resp.ok { ctx.state.write().await.gssi_session_active = Some(true); }
                        command_reply(id, resp, ctx).await
                    }
                    Err(e) => error_reply(id, e),
                },
                Err(e) => error_reply(id, e),
            }
        }
        WsRequest::GssiStop { id } => {
            let m = ctx.state.read().await.model;
            match gssi_stop(m) {
                Ok(command) => match execute_command(command, ctx).await {
                    Ok(resp) => {
                        if resp.ok { ctx.state.write().await.gssi_session_active = Some(false); }
                        command_reply(id, resp, ctx).await
                    }
                    Err(e) => error_reply(id, e),
                },
                Err(e) => error_reply(id, e),
            }
        }
        WsRequest::GssiScreen { id, screen } => {
            let m = ctx.state.read().await.model;
            let bookmarks = match screen.as_str() { "bookmarks" => true, "gssi" => false, _ => return error_reply(id, "screen must be bookmarks or gssi".into()) };
            from_builder(id, gssi_screen(m, bookmarks), ctx).await
        }
        WsRequest::GssiSetSingleMode { id, single } => {
            let m = ctx.state.read().await.model;
            match gssi_single_mode(single, m) {
                Ok(command) => match execute_command(command, ctx).await {
                    Ok(resp) => {
                        if resp.ok { ctx.state.write().await.gssi_single_mode = Some(single); }
                        command_reply(id, resp, ctx).await
                    }
                    Err(e) => error_reply(id, e),
                },
                Err(e) => error_reply(id, e),
            }
        }
        WsRequest::GssiGetSingleMode { id } => { let m = ctx.state.read().await.model; from_builder(id, gssi_read_single_mode(m), ctx).await }
        WsRequest::GssiSetHomeFrequency { id, mhz } => { let m = ctx.state.read().await.model; from_builder(id, gssi_home_frequency(mhz, m), ctx).await }
        WsRequest::GssiGetHomeFrequency { id } => { let m = ctx.state.read().await.model; from_builder(id, gssi_read_home_frequency(m), ctx).await }
        WsRequest::GssiListBookmarks { id } => {
            let m = ctx.state.read().await.model;
            match gssi_list_bookmarks(m) {
                Ok(command) => match execute_command(command, ctx).await {
                    Ok(response) => {
                        let count = response.lines.iter().filter(|line| {
                            let p = line.payload.trim();
                            p.starts_with("TK FAA") && !p.contains("---") && p.contains(" ID")
                        }).count() as u16;
                        ctx.state.write().await.gssi_bookmark_count = Some(count);
                        let state = ctx.state.read().await.clone();
                        json!({"type":"gssi_bookmarks_result","id":id,"response":response,"state":state})
                    }
                    Err(e) => error_reply(id, e),
                },
                Err(e) => error_reply(id, e),
            }
        }
        WsRequest::GssiAddBookmark { id, group_id, demodulate, title } => { let m = ctx.state.read().await.model; from_builder(id, gssi_add_bookmark(&group_id, demodulate, &title, m), ctx).await }
        WsRequest::GssiRemoveBookmark { id, index } => { let m = ctx.state.read().await.model; from_builder(id, gssi_remove_bookmark(index, m), ctx).await }
        WsRequest::GssiClearBookmarks { id } => { let m = ctx.state.read().await.model; from_builder(id, gssi_clear_bookmarks(m), ctx).await }
        WsRequest::GssiListGroups { id } => {
            let m = ctx.state.read().await.model;
            match gssi_list_groups(m) {
                Ok(command) => match execute_command(command, ctx).await {
                    Ok(response) => {
                        let count = response.lines.iter().filter(|line| {
                            let p = line.payload.trim();
                            p.starts_with("TK GSA") && !p.contains("---") && p.contains(" ID")
                        }).count() as u16;
                        ctx.state.write().await.gssi_group_count = Some(count);
                        let state = ctx.state.read().await.clone();
                        json!({"type":"gssi_groups_result","id":id,"response":response,"state":state})
                    }
                    Err(e) => error_reply(id, e),
                },
                Err(e) => error_reply(id, e),
            }
        }
        WsRequest::GssiAddGroup { id, group_id, demodulate } => { let m = ctx.state.read().await.model; from_builder(id, gssi_add_group(&group_id, demodulate, m), ctx).await }
        WsRequest::GssiRemoveGroup { id, index } => { let m = ctx.state.read().await.model; from_builder(id, gssi_remove_group(index, m), ctx).await }
        WsRequest::GssiClearGroups { id } => { let m = ctx.state.read().await.model; from_builder(id, gssi_clear_groups(m), ctx).await }
        WsRequest::ReadMemory { id, bank, channel } => match memory_address(bank, channel) {
            Ok(addr) => execute_reply(id, format!("MA{addr}"), ctx).await,
            Err(e) => error_reply(id, e),
        },
        WsRequest::ListMemoryBank { id, bank } => {
            if bank > 39 {
                error_reply(id, "memory bank must be 00..39".into())
            } else {
                match ctx.serial.execute(format!("MA{bank:02}")).await {
                    Ok(response) => {
                        let state = ctx.state.read().await.clone();
                        json!({"type":"memory_bank_result","id":id,"bank":bank,"response":response,"state":state})
                    }
                    Err(e) => error_reply(id, e),
                }
            }
        }
        WsRequest::SelectMemory { id, bank, channel } => match memory_address(bank, channel) {
            Ok(addr) => execute_reply(id, format!("MR{addr}"), ctx).await,
            Err(e) => error_reply(id, e),
        },
        WsRequest::WriteMemory { id, bank, channel, pass, frequency_mhz, step_khz, step_adjust_khz, mode, protect, title } => {
            let model = ctx.state.read().await.model;
            from_builder(id, write_memory_command(bank, channel, pass, frequency_mhz, step_khz, step_adjust_khz, mode, protect, &title, model), ctx).await
        }
        WsRequest::BatchWriteMemory { id, bank, entries, commit } => {
            if bank > 39 {
                return error_reply(id, "memory bank must be 00..39".into());
            }
            if entries.is_empty() {
                return error_reply(id, "batch contains no changed memory channels".into());
            }
            if entries.len() > 50 {
                return error_reply(id, "batch cannot contain more than 50 channels".into());
            }
            let model = ctx.state.read().await.model;
            let mut results = Vec::with_capacity(entries.len());
            let mut ok_count = 0usize;
            for entry in entries {
                let channel = entry.channel;
                let built = write_memory_command(
                    bank, channel, entry.pass, entry.frequency_mhz, entry.step_khz,
                    entry.step_adjust_khz, entry.mode, entry.protect, &entry.title, model,
                );
                match built {
                    Ok(command) => match ctx.serial.execute(command).await {
                        Ok(response) => {
                            if response.ok { ok_count += 1; }
                            results.push(json!({"channel":channel,"ok":response.ok,"response":response}));
                        }
                        Err(e) => results.push(json!({"channel":channel,"ok":false,"error":e})),
                    },
                    Err(e) => results.push(json!({"channel":channel,"ok":false,"error":e})),
                }
            }
            let commit_result = if commit && ok_count > 0 {
                match ctx.serial.execute("MM3").await {
                    Ok(response) => Some(json!({"ok":response.ok,"response":response})),
                    Err(e) => Some(json!({"ok":false,"error":e})),
                }
            } else {
                None
            };
            let state = ctx.state.read().await.clone();
            json!({
                "type":"memory_batch_result", "id":id, "bank":bank,
                "requested":results.len(), "succeeded":ok_count,
                "results":results, "commit":commit_result, "state":state
            })
        }
        WsRequest::CopyMemoryBank { id, source_bank, target_bank, commit } => {
            if source_bank > 39 || target_bank > 39 {
                return error_reply(id, "memory bank must be 00..39".into());
            }
            if source_bank == target_bank {
                return error_reply(id, "source and target bank must be different".into());
            }
            let source = match ctx.serial.execute(format!("MA{source_bank:02}")).await {
                Ok(r) if r.ok => r,
                Ok(_) => return error_reply(id, "receiver rejected the source bank read".into()),
                Err(e) => return error_reply(id, format!("reading source bank failed: {e}")),
            };
            let fixed_size = ctx.state.read().await.model == crate::model::DeviceModel::Dv3;
            let plan = match memory_copy_plan(
                source.lines.iter().map(|line| line.payload.as_str()), source_bank, target_bank,
                fixed_size, source.terminal_code == Some(20),
            ) {
                Ok(plan) => plan,
                Err(e) => return error_reply(id, e),
            };
            let mut results = Vec::new();
            let mut ok_count = 0usize;
            for (ch, command) in plan {
                let deleting = command.starts_with("MQ");
                match ctx.serial.execute(command).await {
                    Ok(response) => {
                        // MQ on an already-empty channel returns code 30; for a bank copy,
                        // that still means the target now matches the empty source channel.
                        let semantic_ok = response.ok || (deleting && response.terminal_code == Some(30));
                        if semantic_ok { ok_count += 1; }
                        results.push(json!({"channel":ch,"ok":semantic_ok,"response":response}));
                    },
                    Err(e) => results.push(json!({"channel":ch,"ok":false,"error":e})),
                }
            }
            let commit_result = if commit && ok_count > 0 {
                match ctx.serial.execute("MM3").await {
                    Ok(response) => Some(json!({"ok":response.ok,"response":response})),
                    Err(e) => Some(json!({"ok":false,"error":e})),
                }
            } else { None };
            let state = ctx.state.read().await.clone();
            json!({"type":"memory_copy_result","id":id,"source_bank":source_bank,"target_bank":target_bank,"succeeded":ok_count,"results":results,"commit":commit_result,"state":state})
        }
        WsRequest::ClearMemoryRange { id, bank, start_channel, end_channel, commit } => {
            if bank > 39 || start_channel > 49 || end_channel > 49 || start_channel > end_channel {
                return error_reply(id, "bank must be 00..39 and channel range must be 00..49".into());
            }
            let mut results = Vec::new();
            let mut ok_count = 0usize;
            for ch in start_channel..=end_channel {
                match ctx.serial.execute(format!("MQ{bank:02}{ch:02}")).await {
                    Ok(response) => {
                        // Code 30 means the channel was already unregistered, which is
                        // already the desired end state for a clear operation.
                        let semantic_ok = response.ok || response.terminal_code == Some(30);
                        if semantic_ok { ok_count += 1; }
                        results.push(json!({"channel":ch,"ok":semantic_ok,"response":response}));
                    },
                    Err(e) => results.push(json!({"channel":ch,"ok":false,"error":e})),
                }
            }
            let commit_result = if commit && ok_count > 0 {
                match ctx.serial.execute("MM3").await {
                    Ok(response) => Some(json!({"ok":response.ok,"response":response})),
                    Err(e) => Some(json!({"ok":false,"error":e})),
                }
            } else { None };
            let state = ctx.state.read().await.clone();
            json!({"type":"memory_clear_result","id":id,"bank":bank,"start_channel":start_channel,"end_channel":end_channel,"succeeded":ok_count,"results":results,"commit":commit_result,"state":state})
        }
        WsRequest::DeleteMemory { id, bank, channel } => match memory_address(bank, channel) {
            Ok(addr) => execute_reply(id, format!("MQ{addr}"), ctx).await,
            Err(e) => error_reply(id, e),
        },
        WsRequest::ReadSearchBank { id, bank } => from_builder(id, bank_command("SR", bank), ctx).await,
        WsRequest::ListSearchBanks { id } => {
            let mut responses = Vec::with_capacity(40);
            for bank in 0u8..40 {
                match ctx.serial.execute(format!("SR{bank:02}")).await {
                    Ok(response) => responses.push(json!({"bank":bank,"response":response})),
                    Err(e) => return error_reply(id, format!("reading search bank {bank:02} failed: {e}")),
                }
            }
            let state = ctx.state.read().await.clone();
            json!({"type":"search_banks_result","id":id,"responses":responses,"state":state})
        }
        WsRequest::WriteSearchBank { id, bank, lower_mhz, upper_mhz, step_khz, step_adjust_khz, mode, auto_frequency, protect, title } => {
            let model = ctx.state.read().await.model;
            from_builder(id, write_search_bank_command(bank, lower_mhz, upper_mhz, step_khz, step_adjust_khz, mode, auto_frequency, protect, &title, model), ctx).await
        }
        WsRequest::BatchWriteSearchBanks { id, entries } => {
            if entries.is_empty() { return error_reply(id, "batch contains no changed search banks".into()); }
            if entries.len() > 40 { return error_reply(id, "batch cannot contain more than 40 search banks".into()); }
            let model = ctx.state.read().await.model;
            let mut results = Vec::with_capacity(entries.len());
            let mut ok_count = 0usize;
            for entry in entries {
                let bank = entry.bank;
                let built = write_search_bank_command(bank, entry.lower_mhz, entry.upper_mhz, entry.step_khz, entry.step_adjust_khz, entry.mode, entry.auto_frequency, entry.protect, &entry.title, model);
                match built {
                    Ok(command) => match ctx.serial.execute(command).await {
                        Ok(response) => { if response.ok { ok_count += 1; } results.push(json!({"bank":bank,"ok":response.ok,"response":response})); },
                        Err(e) => results.push(json!({"bank":bank,"ok":false,"error":e})),
                    },
                    Err(e) => results.push(json!({"bank":bank,"ok":false,"error":e})),
                }
            }
            let state = ctx.state.read().await.clone();
            json!({"type":"search_batch_result","id":id,"requested":results.len(),"succeeded":ok_count,"results":results,"state":state})
        }
        WsRequest::DeleteSearchBank { id, bank } => from_builder(id, bank_command("SX", bank), ctx).await,
        WsRequest::StartSearch { id, bank } => from_builder(id, bank_command("SS", bank), ctx).await,
        WsRequest::StartScan { id, bank } => from_builder(id, bank_command("MS", bank), ctx).await,
        WsRequest::StartVfoSearch { id } => {
            let model = ctx.state.read().await.model;
            if !model.supports_vfo_search() { error_reply(id, "VFO Search VS is not supported by AR-DV10".into()) }
            else { execute_reply(id, "VS".into(), ctx).await }
        },
        WsRequest::Previous { id } => execute_reply(id, "ZJ".into(), ctx).await,
        WsRequest::Next { id } => execute_reply(id, "ZK".into(), ctx).await,
        WsRequest::PowerOn { id } => {
            let power = execute_command("ZP".into(), ctx).await;
            match power {
                Ok(power_resp) => {
                    // Power-on may have occurred while result-code mode was unavailable. Re-enable it and identify.
                    let _ = ctx.serial.execute("RE1").await;
                    let _ = ctx.serial.execute("WI").await;
                    let _ = ctx.serial.execute("VR").await;
                    command_reply(id, power_resp, ctx).await
                }
                Err(e) => error_reply(id, e),
            }
        }
        WsRequest::PowerOff { id } => execute_reply(id, "QP".into(), ctx).await,
        WsRequest::Raw { id, command } => {
            if !ctx.allow_raw {
                return error_reply(id, "raw commands are disabled (set server.allow_raw = true in config.toml to enable)".into());
            }
            from_builder(id, validate_raw(&command), ctx).await
        }
        WsRequest::Auth { .. } => json!({"type":"error","message":"unexpected auth message"}),
    }
}

async fn from_builder(id: Option<String>, command: Result<String, String>, ctx: &WsContext) -> Value {
    match command {
        Ok(command) => execute_reply(id, command, ctx).await,
        Err(e) => error_reply(id, e),
    }
}

async fn execute_reply(id: Option<String>, command: String, ctx: &WsContext) -> Value {
    match execute_command(command, ctx).await {
        Ok(resp) => command_reply(id, resp, ctx).await,
        Err(e) => error_reply(id, e),
    }
}

async fn execute_command(command: String, ctx: &WsContext) -> Result<CommandResponse, String> {
    ctx.serial.execute(command).await
}

async fn command_reply(id: Option<String>, response: CommandResponse, ctx: &WsContext) -> Value {
    let state = ctx.state.read().await.clone();
    json!({"type":"command_result","id":id,"response":response,"state":state})
}

async fn recording_action_reply(
    id: Option<String>,
    command: &str,
    expected_recording: bool,
    ctx: &WsContext,
) -> Value {
    // AR-DV1 may start/stop SD recording without returning an acknowledgement.
    // Use a short wait and then verify the actual receiver state with SD PST.
    let action = ctx
        .serial
        .execute_with_timeout(command, Duration::from_millis(900))
        .await;

    let action_timeout = matches!(&action, Err(e) if e.starts_with("timeout waiting for response"));
    if let Err(e) = &action {
        if !action_timeout {
            return error_reply(id, e.clone());
        }
    }

    tokio::time::sleep(Duration::from_millis(180)).await;
    match ctx.serial.execute("SD PST").await {
        Ok(status) => {
            let state = ctx.state.read().await.clone();
            let reported = status.lines.iter().rev()
                .find_map(|line| crate::protocol::recording_status(&line.payload));
            let state_ok = status.ok && reported == Some(u8::from(expected_recording));
            json!({
                "type":"recording_action_result",
                "id":id,
                "ok":state_ok,
                "action":if expected_recording {"start"} else {"stop"},
                "action_response":action.ok(),
                "action_ack_timeout":action_timeout,
                "status_response":status,
                "state":state
            })
        }
        Err(e) => {
            if action_timeout {
                error_reply(id, format!("{command} returned no acknowledgement and SD PST verification failed: {e}"))
            } else {
                error_reply(id, format!("SD PST verification failed after {command}: {e}"))
            }
        }
    }
}

async fn state_reply(id: Option<String>, ctx: &WsContext) -> Value {
    let state = ctx.state.read().await.clone();
    json!({"type":"state","id":id,"state":state})
}

fn memory_copy_plan<'a>(
    lines: impl Iterator<Item = &'a str>,
    source: u8,
    target: u8,
    fixed_size: bool,
    read_complete: bool,
) -> Result<Vec<(String, String)>, String> {
    let bank_prefix = format!("{source:02}");
    let mut plan = Vec::new();
    for line in lines.map(str::trim).filter(|line| !line.is_empty()) {
        let (record, is_mx) = if let Some(record) = line.strip_prefix("MX") {
            (record, true)
        } else if let Some(record) = line.strip_prefix("MA") {
            (record, false)
        } else {
            return Err("unexpected record in source bank".into());
        };
        let record = record.strip_prefix(&bank_prefix).ok_or("unexpected bank in source response")?;
        let ch = record.get(..2).filter(|ch| ch.bytes().all(|b| b.is_ascii_digit()))
            .ok_or("invalid channel in source response")?;
        if ch.parse::<usize>().ok() != Some(plan.len()) {
            return Err("missing, duplicate or out-of-order channel in source bank".into());
        }
        let body = record[2..].trim();
        let empty = body.bytes().all(|b| b == b'-' || b.is_ascii_whitespace())
            && body.bytes().filter(|&b| b == b'-').count() >= 3;
        let command = if empty {
            format!("MQ{target:02}{ch}")
        } else {
            if !is_mx { return Err(format!("unrecognized MA record CH {ch}")); }
            let has_frequency = body.split_ascii_whitespace()
                .take_while(|field| !field.starts_with("TT"))
                .filter_map(|field| field.strip_prefix("RF"))
                .any(|rf| rf.parse::<f64>().is_ok_and(|mhz| mhz.is_finite() && mhz > 0.0));
            if !has_frequency {
                return Err(format!("invalid source record CH {ch}"));
            }
            format!("MX{target:02}{record}")
        };
        plan.push((ch.to_owned(), command));
    }
    // DV3 banks contain 50 channels. DV1 banks may be resized. A short list
    // is usable only when the receiver explicitly terminated its MA response.
    if plan.is_empty() || ((fixed_size || !read_complete) && plan.len() != 50) {
        return Err("incomplete source bank response".into());
    }
    Ok(plan)
}

#[cfg(test)]
mod memory_copy_tests {
    use super::memory_copy_plan;

    #[test]
    fn only_an_empty_record_deletes_and_partial_banks_do_not_copy() {
        let mut lines: Vec<_> = (0..50).map(|ch| format!("MX00{ch:02} ---")).collect();
        lines[0] = "MX0000 --------".into();
        lines[1] = "MX0001 MP0 RF433.50000 MD070 PT0 TTWX---LOCAL".into();
        let plan = memory_copy_plan(lines.iter().map(String::as_str), 0, 1, true, true).unwrap();
        assert_eq!(plan[0].1, "MQ0100");
        assert_eq!(plan[1].1, "MX0101 MP0 RF433.50000 MD070 PT0 TTWX---LOCAL");
        lines[49] = lines[0].clone();
        assert!(memory_copy_plan(lines.iter().map(String::as_str), 0, 1, true, true).is_err());
        assert!(memory_copy_plan(lines[..49].iter().map(String::as_str), 0, 1, true, true).is_err());
    }
    #[test]
    fn resized_bank_requires_contiguous_addresses_and_a_completed_read() {
        let lines = ["MA0200 - - -", "MX0201 MP0 RF145.5 TT---", "MX0202 ---"];
        let plan = memory_copy_plan(lines.into_iter(), 2, 4, false, true).unwrap();
        assert_eq!(plan[0].1, "MQ0400");
        assert_eq!(plan[1].1, "MX0401 MP0 RF145.5 TT---");
        assert_eq!(plan[2].1, "MQ0402");
        assert!(memory_copy_plan(lines.into_iter(), 2, 4, false, false).is_err());
        assert!(memory_copy_plan(lines.into_iter(), 2, 4, true, true).is_err());
        for bad in ["MA0202 - - -", "MX0301 ---", "MA0201 TT---", "unknown"] {
            assert!(memory_copy_plan(["MA0200 ---", bad].into_iter(), 2, 4, false, true).is_err());
        }
    }

}

fn error_reply(id: Option<String>, message: String) -> Value {
    json!({"type":"error","id":id,"message":message})
}

async fn send_json(socket: &mut WebSocket, value: &Value) -> Result<(), axum::Error> {
    socket.send(Message::Text(value.to_string().into())).await
}
