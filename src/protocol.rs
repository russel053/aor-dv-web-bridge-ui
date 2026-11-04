use crate::model::{detect_model, DeviceModel};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct ParsedLine {
    pub raw: String,
    pub result_code: Option<u8>,
    pub payload: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceState {
    pub serial_path: String,
    pub serial_baud: u32,
    pub serial_connected: bool,
    pub serial_reconnecting: bool,
    pub device_responsive: bool,
    pub model: DeviceModel,
    pub firmware: Option<String>,
    pub receive_mode: Option<String>,
    pub vfo: Option<String>,
    pub bank: Option<u8>,
    pub channel: Option<u8>,
    pub memory_title: Option<String>,
    pub frequency_mhz: Option<f64>,
    pub step_khz: Option<f64>,
    pub step_adjust_khz: Option<f64>,
    pub audio_gain: Option<u8>,
    pub demod: Option<String>,
    pub if_bandwidth: Option<u8>,
    pub agc: Option<u8>,
    pub s_meter: Option<i16>,
    pub squelch_state: Option<u8>,
    pub dmr_color_code: Option<u8>,
    pub dmr_rx_color_code: Option<u8>,
    pub dmr_slot: Option<u8>,
    pub nxdn_ran: Option<u8>,
    pub nxdn_rx_ran: Option<u8>,
    pub p25_nac: Option<String>,
    pub p25_rx_nac: Option<String>,
    pub tetra_slot: Option<u8>,
    pub tetra_rx_slot: Option<u8>,
    pub gssi_single_mode: Option<bool>,
    pub gssi_home_frequency_mhz: Option<f64>,
    pub gssi_session_active: Option<bool>,
    pub gssi_bookmark_count: Option<u16>,
    pub gssi_group_count: Option<u16>,
    pub sd_recording_state: Option<u8>,
    pub last_line: Option<String>,
    pub last_error: Option<String>,
}

impl DeviceState {
    pub fn new(serial_path: String, serial_baud: u32) -> Self {
        Self {
            serial_path,
            serial_baud,
            serial_connected: false,
            serial_reconnecting: false,
            device_responsive: false,
            model: DeviceModel::Unknown,
            firmware: None,
            receive_mode: None,
            vfo: None,
            bank: None,
            channel: None,
            memory_title: None,
            frequency_mhz: None,
            step_khz: None,
            step_adjust_khz: None,
            audio_gain: None,
            demod: None,
            if_bandwidth: None,
            agc: None,
            s_meter: None,
            squelch_state: None,
            dmr_color_code: None,
            dmr_rx_color_code: None,
            dmr_slot: None,
            nxdn_ran: None,
            nxdn_rx_ran: None,
            p25_nac: None,
            p25_rx_nac: None,
            tetra_slot: None,
            tetra_rx_slot: None,
            gssi_single_mode: None,
            gssi_home_frequency_mhz: None,
            gssi_session_active: None,
            gssi_bookmark_count: None,
            gssi_group_count: None,
            sd_recording_state: None,
            last_line: None,
            last_error: None,
        }
    }

    pub fn apply_line(&mut self, parsed: &ParsedLine) {
        self.last_line = Some(parsed.raw.clone());
        if parsed.result_code.is_some() {
            self.device_responsive = true;
        }

        let payload = parsed.payload.trim();
        // Stored records have their own RF, ST, MD and title fields.
        if ["MA", "MX", "SE", "VI ", "MW", "OL", "TR", "SD DIR", "TK FAA", "TK GSA"]
            .iter().any(|prefix| payload.starts_with(prefix))
        {
            return;
        }
        let detected = detect_model(payload);
        if detected != DeviceModel::Unknown {
            self.model = detected;
        }

        if payload.starts_with("VR") && payload.len() > 2 {
            self.firmware = Some(payload.to_string());
        }

        self.parse_mode_prefix(payload);
        if let Some(v) = payload.strip_prefix("TK SNG") {
            self.gssi_single_mode = match v.trim().chars().next() { Some('1') => Some(true), Some('0') => Some(false), _ => self.gssi_single_mode };
        }
        if let Some(v) = payload.strip_prefix("TK HOM") {
            if let Ok(freq) = v.trim().parse::<f64>() { self.gssi_home_frequency_mhz = Some(freq); }
        }
        let status = recording_status(payload).or_else(|| {
            // During recording an RX frame can start with mode modifiers
            // (e.g. "RX AL1 SD PST1 VFA ..."). Ignore the free-form title.
            payload.strip_prefix("RX ")?.split(" TT").next()?
                .split_once("SD ").and_then(|(_, rest)| recording_status_value(rest))
        });
        if let Some(status) = status { self.sd_recording_state = Some(status); }
        for token in payload.split_ascii_whitespace() {
            self.apply_token(token);
        }
    }

    fn parse_mode_prefix(&mut self, payload: &str) {
        let mut tokens = payload.split_ascii_whitespace();
        let first = tokens.next().unwrap_or_default();
        let mode_token = if first == "RX" { tokens.next().unwrap_or_default() } else { first };

        if let Some(v) = mode_token.strip_prefix("VF") {
            if matches!(v, "A" | "B" | "Z") {
                self.receive_mode = Some("vfo".into());
                self.vfo = Some(v.into());
                self.bank = None;
                self.channel = None;
            }
        } else if mode_token == "VS" {
            self.receive_mode = Some("vfo_search".into());
        } else if let Some(v) = mode_token.strip_prefix("MR") {
            if v.len() >= 4 {
                self.receive_mode = Some("memory".into());
                self.bank = v[0..2].parse().ok();
                self.channel = v[2..4].parse().ok();
            }
        } else if let Some(v) = mode_token.strip_prefix("MS") {
            if v.len() >= 2 {
                self.receive_mode = Some("scan".into());
                self.bank = v[0..2].parse().ok();
                self.channel = v.get(2..4).and_then(|s| s.parse().ok());
            }
        } else if let Some(v) = mode_token.strip_prefix("SR") {
            if v.len() >= 2 {
                self.receive_mode = Some("search".into());
                self.bank = v[0..2].parse().ok();
            }
        } else if let Some(v) = mode_token.strip_prefix("CY") {
            if v.len() >= 2 {
                self.receive_mode = Some("cyber_search".into());
                self.bank = v[0..2].parse().ok();
            }
        }
    }

    fn apply_token(&mut self, token: &str) {
        if let Some(v) = token.strip_prefix("RF") {
            if let Ok(freq) = v.parse::<f64>() { self.frequency_mhz = Some(freq); }
        } else if let Some(v) = token.strip_prefix("ST") {
            if let Ok(step) = v.parse::<f64>() { self.step_khz = Some(step); }
        } else if let Some(v) = token.strip_prefix("SH") {
            if let Ok(step) = v.parse::<f64>() { self.step_adjust_khz = Some(step); }
        } else if let Some(v) = token.strip_prefix("AG") {
            if let Ok(gain) = v.parse::<u8>() { self.audio_gain = Some(gain); }
        } else if let Some(v) = token.strip_prefix("MD") {
            if !v.is_empty() { self.demod = Some(v.to_string()); }
        } else if let Some(v) = token.strip_prefix("IF") {
            if let Ok(n) = v.parse::<u8>() { self.if_bandwidth = Some(n); }
        } else if let Some(v) = token.strip_prefix("AC") {
            if let Ok(n) = v.parse::<u8>() { self.agc = Some(n); }
        } else if let Some(v) = token.strip_prefix("LM") {
            if v.len() >= 2 {
                let (level, sq) = v.split_at(v.len() - 1);
                self.squelch_state = sq.parse::<u8>().ok();
                self.s_meter = level.parse::<i16>().ok();
            }
        } else if let Some(v) = token.strip_prefix("CC") {
            let mut parts = v.split(',');
            self.dmr_color_code = parts.next().and_then(|s| s.parse().ok());
            self.dmr_rx_color_code = parts.next().and_then(|s| s.parse().ok());
        } else if let Some(v) = token.strip_prefix("OT") {
            self.dmr_slot = v.parse().ok();
        } else if let Some(v) = token.strip_prefix("NC") {
            let mut parts = v.split(',');
            self.nxdn_ran = parts.next().and_then(|s| s.parse().ok());
            self.nxdn_rx_ran = parts.next().and_then(|s| s.parse().ok());
        } else if let Some(v) = token.strip_prefix("PC") {
            let mut parts = v.split(',');
            self.p25_nac = parts.next().map(str::to_string);
            self.p25_rx_nac = parts.next().map(str::to_string);
        } else if let Some(v) = token.strip_prefix("TS") {
            let chars: Vec<char> = v.chars().collect();
            if chars.len() >= 2 {
                self.tetra_rx_slot = chars[0].to_digit(10).map(|n| n as u8);
                self.tetra_slot = chars[1].to_digit(10).map(|n| n as u8);
            }
        } else if let Some(v) = token.strip_prefix("TT") {
            if !v.is_empty() { self.memory_title = Some(v.to_string()); }
        }
    }
}

pub(crate) fn recording_status(payload: &str) -> Option<u8> {
    recording_status_value(payload.strip_prefix("SD ")?)
}

fn recording_status_value(payload: &str) -> Option<u8> {
    let value = payload.strip_prefix("PST").or_else(|| payload.strip_prefix("ST"))?;
    value.split_ascii_whitespace().next()?.parse().ok()
}

pub fn parse_line(line: impl Into<String>) -> ParsedLine {
    let raw = line.into().trim_end_matches(|c| c == '\r' || c == '\n').to_string();
    let bytes = raw.as_bytes();
    let result_code = if bytes.len() >= 2 && bytes[0].is_ascii_digit() && bytes[1].is_ascii_digit() {
        let code = (bytes[0] - b'0') * 10 + (bytes[1] - b'0');
        match code {
            10 | 11 | 20 | 21 | 30 | 40 | 50 | 60 => Some(code),
            _ => None,
        }
    } else { None };
    let payload = result_code
        .map(|_| raw[2..].trim_start().to_string())
        .unwrap_or_else(|| raw.trim_start().to_string());
    ParsedLine { raw, result_code, payload }
}

pub fn is_terminal_code(code: u8) -> bool { matches!(code, 20 | 30 | 40 | 50 | 60) }
pub fn is_success_code(code: u8) -> bool { matches!(code, 10 | 11 | 20 | 21) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_result_prefix() {
        let p = parse_line("20RX VFA RF0145.50000 ST012.50 MD070 LM1231\r\n");
        assert_eq!(p.result_code, Some(20));
        assert!(p.payload.starts_with("RX "));
    }

    #[test]
    fn rx_recording_modifier_updates_state_but_cannot_confirm_an_sd_query() {
        let mut state = DeviceState::new("mock".into(), 115_200);
        let payload = "RX AL1 SD PST1 VFA RF0145.50000";
        state.apply_line(&parse_line(payload));
        assert_eq!(state.sd_recording_state, Some(1));
        assert_eq!(recording_status(payload), None);
        state.apply_line(&parse_line("RX MR0001 RF0145.50000 TTSD PST0"));
        assert_eq!(state.sd_recording_state, Some(1));
    }

    #[test]
    fn stored_records_do_not_retune_the_live_state() {
        let mut s = DeviceState::new("mock".into(), 115_200);
        s.apply_line(&parse_line("20RX VFA RF0145.50000 ST012.50 SH000.00 MD070"));
        for record in [
            "20MA0001 - - -",
            "21MA0001 RF0433.12500 ST025.00 MD010 TTAR-DV3",
            "21MX0001 MP0 RF0433.12500 ST025.00 SH005.00 MD010 PT0 TTAR-DV3",
            "20SE00 SL0144.00000 SU0146.00000 ST005.00 SH003.00 MD010 TTSEARCH",
            "20VI VFZ RF0433.12500 ST025.00 SH005.00 MD010",
            "20OL02 RF0433.12500",
            "20MW01 PT0 TTBANK",
            "21TK FAA001 ID123 TTBOOKMARK",
            "20TK GSA001 ID123 TTGROUP",
        ] {
            s.apply_line(&parse_line(record));
            assert_eq!(s.last_line.as_deref(), Some(record));
            assert_eq!(s.model, DeviceModel::Unknown);
            assert_eq!(s.vfo.as_deref(), Some("A"));
            assert_eq!(s.frequency_mhz, Some(145.5));
            assert_eq!(s.step_khz, Some(12.5));
            assert_eq!(s.step_adjust_khz, Some(0.0));
            assert_eq!(s.demod.as_deref(), Some("070"));
            assert_eq!(s.memory_title, None);
        }
    }

    #[test]
    fn updates_state_from_rx() {
        let p = parse_line("20RX VFA RF0145.50000 ST012.50 MD070 LM1231");
        let mut state = DeviceState::new("/dev/null".into(), 115_200);
        state.apply_line(&p);
        assert_eq!(state.frequency_mhz, Some(145.5));
        assert_eq!(state.step_khz, Some(12.5));
        assert_eq!(state.demod.as_deref(), Some("070"));
        assert_eq!(state.squelch_state, Some(1));
        assert_eq!(state.vfo.as_deref(), Some("A"));
    }
}
