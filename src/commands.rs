use crate::model::DeviceModel;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DemodMode {
    Auto,
    Fm,
    Am,
    Sah,
    Sal,
    Usb,
    Lsb,
    Cw,
    DStar,
    Yaesu,
    Alinco,
    DcrNxdn,
    P25,
    Dpmr,
    Dmr,
    TetraDm,
    TetraTc,
}

impl DemodMode {
    pub fn command(&self, model: DeviceModel) -> Result<String, String> {
        let cmd = match self {
            DemodMode::Auto => "MD000",
            DemodMode::Fm => "MD0F0",
            DemodMode::Am => "MD0F1",
            DemodMode::Sah => "MD0F2",
            DemodMode::Sal => "MD0F3",
            DemodMode::Usb => "MD0F4",
            DemodMode::Lsb => "MD0F5",
            DemodMode::Cw => "MD0F6",
            DemodMode::DStar => "MD010",
            DemodMode::Yaesu => "MD020",
            DemodMode::Alinco => "MD030",
            DemodMode::DcrNxdn => "MD040",
            DemodMode::P25 => "MD050",
            DemodMode::Dpmr => "MD060",
            DemodMode::Dmr => "MD070",
            DemodMode::TetraDm => "MD080",
            DemodMode::TetraTc => {
                if !model.supports_tetra_tc() {
                    return Err("TETRA T-TC demodulation is not supported by AR-DV10".into());
                }
                "MD090"
            }
        };
        Ok(cmd.into())
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SquelchMode {
    Auto,
    Noise,
    Level,
}

impl SquelchMode {
    pub fn command(&self) -> &'static str {
        match self {
            SquelchMode::Auto => "SQ0",
            SquelchMode::Noise => "SQ1",
            SquelchMode::Level => "SQ2",
        }
    }
}

pub fn set_frequency(mhz: f64, model: DeviceModel) -> Result<String, String> {
    if !mhz.is_finite() || mhz < 0.1 || mhz > model.max_frequency_mhz() {
        return Err(format!(
            "frequency out of range for {:?}: 0.1..={} MHz",
            model,
            model.max_frequency_mhz()
        ));
    }
    Ok(format!("RF{mhz:.5}"))
}

pub fn set_audio_gain(value: u8, model: DeviceModel) -> Result<String, String> {
    if !model.supports_audio_gain() {
        return Err("audio gain command AG is not supported by AR-DV10".into());
    }
    (value <= 99)
        .then(|| format!("AG{value:02}"))
        .ok_or_else(|| "audio gain must be 0..99".into())
}

pub fn set_noise_squelch(value: u8, model: DeviceModel) -> Result<String, String> {
    let max = if model == DeviceModel::Dv10 { 39 } else { 99 };
    (value <= max)
        .then(|| format!("NQ{value:02}"))
        .ok_or_else(|| format!("noise squelch must be 0..{max} for {:?}", model))
}

pub fn set_dmr_color_code(value: u8) -> Result<String, String> {
    (value <= 16)
        .then(|| format!("CC{value:02}"))
        .ok_or_else(|| "DMR color code must be 0..16".into())
}

pub fn set_dmr_slot(value: u8) -> Result<String, String> {
    (value <= 3)
        .then(|| format!("OT{value}"))
        .ok_or_else(|| "DMR slot selector must be 0..3".into())
}

pub fn set_nxdn_ran(value: u8) -> Result<String, String> {
    (value <= 64)
        .then(|| format!("NC{value:02}"))
        .ok_or_else(|| "NXDN RAN must be 0..64".into())
}

pub fn set_p25_nac(value: &str) -> Result<String, String> {
    let value = value.trim().trim_start_matches("0x").trim_start_matches("0X");
    let nac = u16::from_str_radix(value, 16).map_err(|_| "P25 NAC must be hexadecimal 000..FFF")?;
    if nac > 0x0fff {
        return Err("P25 NAC must be hexadecimal 000..FFF".into());
    }
    Ok(format!("PC{nac:03X}"))
}

pub fn set_tetra_slot(value: u8, model: DeviceModel) -> Result<String, String> {
    if !model.supports_tetra_slot() {
        return Err("TETRA slot command TS is not supported by AR-DV10".into());
    }
    (value <= 4)
        .then(|| format!("TS0{value}"))
        .ok_or_else(|| "TETRA slot must be 0..4".into())
}

pub fn bank_command(prefix: &str, bank: u8) -> Result<String, String> {
    if bank > 39 {
        return Err("bank must be 0..39".into());
    }
    Ok(format!("{prefix}{bank:02}"))
}

pub fn validate_raw(command: &str) -> Result<String, String> {
    let command = command.trim();
    if command.is_empty() {
        return Err("raw command is empty".into());
    }
    if command.len() > 256 {
        return Err("raw command too long".into());
    }
    if command.contains('\r') || command.contains('\n') {
        return Err("raw command must not contain CR/LF".into());
    }
    if !command.is_ascii() {
        return Err("raw command must be ASCII".into());
    }
    Ok(command.to_ascii_uppercase())
}

pub fn select_vfo(vfo: &str) -> Result<String, String> {
    match vfo.trim().to_ascii_uppercase().as_str() {
        "A" | "B" | "Z" => Ok(format!("VF{}", vfo.trim().to_ascii_uppercase())),
        _ => Err("VFO must be A, B, or Z".into()),
    }
}

pub fn set_step(khz: f64) -> Result<String, String> {
    const ALLOWED: &[f64] = &[0.01, 0.05, 1.0, 2.0, 5.0, 6.25, 7.5, 8.33, 9.0, 10.0, 12.5, 15.0, 20.0, 25.0, 30.0, 50.0, 100.0, 500.0];
    if !khz.is_finite() || !ALLOWED.iter().any(|v| (v - khz).abs() < 0.001) {
        return Err("unsupported frequency step".into());
    }
    Ok(format!("ST{khz:06.2}"))
}

pub fn set_step_adjust(khz: f64) -> Result<String, String> {
    const ALLOWED: &[f64] = &[0.0, 0.05, 0.25, 0.5, 1.0, 2.5, 3.12, 3.75, 4.16, 4.5, 5.0, 6.25, 10.0, 12.5, 15.0, 25.0, 50.0, 250.0];
    if !khz.is_finite() || !ALLOWED.iter().any(|v| (v - khz).abs() < 0.001) {
        return Err("unsupported step-adjust value".into());
    }
    Ok(format!("SH{khz:06.2}"))
}

pub fn set_if_bandwidth(value: u8) -> Result<String, String> {
    (value <= 4).then(|| format!("IF{value}"))
        .ok_or_else(|| "IF bandwidth selector must be 0..4".into())
}

pub fn set_agc(value: u8) -> Result<String, String> {
    (value <= 3).then(|| format!("AC{value}"))
        .ok_or_else(|| "AGC must be 0..3".into())
}

pub fn memory_address(bank: u8, channel: u8) -> Result<String, String> {
    if bank > 39 { return Err("memory bank must be 0..39".into()); }
    if channel > 49 { return Err("memory channel must be 0..49".into()); }
    Ok(format!("{bank:02}{channel:02}"))
}

pub fn write_memory_command(
    bank: u8,
    channel: u8,
    pass: bool,
    frequency_mhz: f64,
    step_khz: f64,
    step_adjust_khz: f64,
    mode: DemodMode,
    protect: bool,
    title: &str,
    model: DeviceModel,
) -> Result<String, String> {
    let address = memory_address(bank, channel)?;
    let rf = set_frequency(frequency_mhz, model)?;
    let st = set_step(step_khz)?;
    let sh = set_step_adjust(step_adjust_khz)?;
    let md = mode.command(model)?;
    let title = sanitize_title(title, 12)?;
    Ok(format!("MX{address} MP{} {rf} {st} {sh} {md} PT{} TT{title}", pass as u8, protect as u8))
}

pub fn write_search_bank_command(
    bank: u8,
    lower_mhz: f64,
    upper_mhz: f64,
    step_khz: f64,
    step_adjust_khz: f64,
    mode: DemodMode,
    auto_frequency: bool,
    protect: bool,
    title: &str,
    model: DeviceModel,
) -> Result<String, String> {
    if bank > 39 { return Err("search bank must be 0..39".into()); }
    if lower_mhz >= upper_mhz { return Err("search lower frequency must be below upper frequency".into()); }
    let sl = set_frequency(lower_mhz, model)?.replacen("RF", "SL", 1);
    let su = set_frequency(upper_mhz, model)?.replacen("RF", "SU", 1);
    let st = set_step(step_khz)?;
    let sh = set_step_adjust(step_adjust_khz)?;
    let md = mode.command(model)?;
    let title = sanitize_title(title, 12)?;
    if model == DeviceModel::Dv3 {
        Ok(format!("SE{bank:02} {sl} {su} {st} {sh} {md} AU{} PT{} TT{title}", auto_frequency as u8, protect as u8))
    } else {
        Ok(format!("SE{bank:02} {sl} {su} {st} {sh} {md} PT{} TT{title}", protect as u8))
    }
}

fn sanitize_title(title: &str, max_chars: usize) -> Result<String, String> {
    let title = title.trim();
    if !title.is_ascii() { return Err("title must be ASCII for receiver compatibility".into()); }
    if title.chars().count() > max_chars { return Err(format!("title must be at most {max_chars} characters")); }
    if title.contains('\r') || title.contains('\n') { return Err("title must not contain CR/LF".into()); }
    Ok(title.to_string())
}


fn require_gssi_model(model: DeviceModel) -> Result<(), String> {
    if model.supports_gssi() { Ok(()) } else { Err("TETRA GSSI commands are supported by AR-DV1 / AR-DV3 / AR-DV10".into()) }
}

pub fn gssi_start(model: DeviceModel) -> Result<String, String> {
    require_gssi_model(model)?;
    Ok("TK STR".into())
}

pub fn gssi_stop(model: DeviceModel) -> Result<String, String> {
    require_gssi_model(model)?;
    Ok("TK STP".into())
}

pub fn gssi_screen(model: DeviceModel, bookmarks: bool) -> Result<String, String> {
    require_gssi_model(model)?;
    Ok(if bookmarks { "TK FAV" } else { "TK GSS" }.into())
}

pub fn gssi_single_mode(single: bool, model: DeviceModel) -> Result<String, String> {
    require_gssi_model(model)?;
    Ok(format!("TK SNG{}", if single { 1 } else { 0 }))
}

pub fn gssi_read_single_mode(model: DeviceModel) -> Result<String, String> {
    require_gssi_model(model)?;
    Ok("TK SNG".into())
}

pub fn gssi_home_frequency(mhz: f64, model: DeviceModel) -> Result<String, String> {
    if model != DeviceModel::Dv10 { return Err("TK HOM setting is AR-DV10-only".into()); }
    if !mhz.is_finite() || !(0.1..=1300.0).contains(&mhz) { return Err("GSSI home frequency must be 0.1..1300.0 MHz".into()); }
    Ok(format!("TK HOM{mhz:.5}"))
}

pub fn gssi_read_home_frequency(model: DeviceModel) -> Result<String, String> {
    if model != DeviceModel::Dv10 { return Err("TK HOM read is AR-DV10-only".into()); }
    Ok("TK HOM".into())
}

pub fn gssi_list_bookmarks(model: DeviceModel) -> Result<String, String> {
    require_gssi_model(model)?;
    Ok("TK FAA".into())
}

pub fn gssi_list_groups(model: DeviceModel) -> Result<String, String> {
    require_gssi_model(model)?;
    Ok("TK GSA".into())
}

fn validate_gssi_id(id: &str) -> Result<String, String> {
    let id = id.trim();
    if id.len() != 10 || !id.bytes().all(|b| b.is_ascii_digit()) { return Err("GSSI Group ID must be exactly 10 decimal digits".into()); }
    Ok(id.to_string())
}

pub fn gssi_add_bookmark(id: &str, demodulate: bool, title: &str, model: DeviceModel) -> Result<String, String> {
    require_gssi_model(model)?;
    let id = validate_gssi_id(id)?;
    let title = sanitize_title(title, 12)?;
    Ok(format!("TK FAX00 ID{id} LI{} TT{title}", demodulate as u8))
}

pub fn gssi_remove_bookmark(index: u8, model: DeviceModel) -> Result<String, String> {
    require_gssi_model(model)?;
    if index > 49 { return Err("bookmark index must be 00..49".into()); }
    Ok(format!("TK FAQ{index:02}"))
}

pub fn gssi_clear_bookmarks(model: DeviceModel) -> Result<String, String> {
    require_gssi_model(model)?;
    Ok("TK FAQ%".into())
}

pub fn gssi_add_group(id: &str, demodulate: bool, model: DeviceModel) -> Result<String, String> {
    require_gssi_model(model)?;
    let id = validate_gssi_id(id)?;
    Ok(format!("TK GSX000 ID{id} LI{}", demodulate as u8))
}

pub fn gssi_remove_group(index: u16, model: DeviceModel) -> Result<String, String> {
    require_gssi_model(model)?;
    if index > 199 { return Err("GSSI list index must be 000..199".into()); }
    Ok(format!("TK GSQ{index:03}"))
}

pub fn gssi_clear_groups(model: DeviceModel) -> Result<String, String> {
    require_gssi_model(model)?;
    Ok("TK GSQ%".into())
}
