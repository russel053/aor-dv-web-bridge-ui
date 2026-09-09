use serde::Deserialize;
use std::{fs, net::SocketAddr, path::{Path, PathBuf}, time::Duration};

#[derive(Debug, Clone)]
pub struct Config {
    pub config_path: PathBuf,
    pub serial_path: String,
    pub baud: u32,
    pub bind: SocketAddr,
    pub allow_raw: bool,
    pub ws_token: Option<String>,
    pub command_timeout: Duration,
    pub auto_reconnect: bool,
    pub reconnect_delay: Duration,
    pub status_poll_enabled: bool,
    pub status_poll_interval: Duration,
    pub log_level: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct FileConfig {
    server: ServerConfig,
    serial: SerialConfig,
    logging: LoggingConfig,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
struct ServerConfig {
    bind: String,
    allow_raw: bool,
    ws_token: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
struct SerialConfig {
    path: String,
    baud: u32,
    command_timeout_ms: u64,
    auto_reconnect: bool,
    reconnect_delay_ms: u64,
    status_poll_enabled: bool,
    status_poll_interval_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
struct LoggingConfig {
    level: String,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1:8080".into(),
            allow_raw: false,
            ws_token: String::new(),
        }
    }
}

impl Default for SerialConfig {
    fn default() -> Self {
        Self {
            path: default_serial_path().into(),
            baud: 115_200,
            command_timeout_ms: 2_500,
            auto_reconnect: true,
            reconnect_delay_ms: 1_500,
            status_poll_enabled: true,
            status_poll_interval_ms: 750,
        }
    }
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self { level: "info".into() }
    }
}

impl Config {
    pub fn from_args() -> Result<Self, String> {
        let path = config_path_from_args()?;
        Self::from_file(path)
    }

    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let text = fs::read_to_string(path)
            .map_err(|e| format!("cannot read config {}: {e}", path.display()))?;
        let raw: FileConfig = toml::from_str(&text)
            .map_err(|e| format!("invalid TOML in {}: {e}", path.display()))?;

        // Serial settings are intentionally not validated against hardware at service startup.
        // The daemon must be able to serve the Web GUI for debugging even when the
        // receiver or /dev node is absent. Runtime validation happens on Connect.

        let bind: SocketAddr = raw.server.bind.parse()
            .map_err(|e| format!("invalid server.bind '{}': {e}", raw.server.bind))?;
        let ws_token = normalize_secret(raw.server.ws_token);
        let log_level = raw.logging.level.trim().to_string();
        if log_level.is_empty() {
            return Err("logging.level must not be empty".into());
        }

        Ok(Self {
            config_path: path.to_path_buf(),
            serial_path: raw.serial.path,
            baud: raw.serial.baud,
            bind,
            allow_raw: raw.server.allow_raw,
            ws_token,
            command_timeout: Duration::from_millis(raw.serial.command_timeout_ms),
            auto_reconnect: raw.serial.auto_reconnect,
            reconnect_delay: Duration::from_millis(raw.serial.reconnect_delay_ms.max(250)),
            status_poll_enabled: raw.serial.status_poll_enabled,
            status_poll_interval: Duration::from_millis(raw.serial.status_poll_interval_ms.max(250)),
            log_level,
        })
    }
}

fn normalize_secret(value: String) -> Option<String> {
    let value = value.trim().to_string();
    (!value.is_empty()).then_some(value)
}

fn config_path_from_args() -> Result<PathBuf, String> {
    let mut args = std::env::args().skip(1);
    let mut path = PathBuf::from("config.toml");

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-c" | "--config" => {
                let Some(value) = args.next() else {
                    return Err(format!("{arg} requires a path"));
                };
                path = PathBuf::from(value);
            }
            "-h" | "--help" => {
                println!("aor-dv-web-bridge\n\nUsage: aor-dv-web-bridge [--config PATH]\n\nDefault config: ./config.toml");
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    Ok(path)
}

fn default_serial_path() -> &'static str {
    #[cfg(windows)]
    {
        "COM3"
    }
    #[cfg(not(windows))]
    {
        "/dev/ttyUSB0"
    }
}
