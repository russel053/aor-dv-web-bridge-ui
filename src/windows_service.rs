#![cfg(windows)]

use crate::{app, config::Config, init_logging};
use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};
use windows_service::{
    define_windows_service,
    service::{
        ServiceAccess, ServiceControl, ServiceControlAccept, ServiceErrorControl, ServiceExitCode,
        ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
    },
    service_control_handler::{self, ServiceControlHandlerResult},
    service_dispatcher,
    service_manager::{ServiceManager, ServiceManagerAccess},
};

const SERVICE_NAME: &str = "AorDvWebBridge";
const SERVICE_DISPLAY_NAME: &str = "AOR DV Web Bridge";

define_windows_service!(ffi_service_main, service_main);

pub fn handle_cli() -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
    let args: Vec<OsString> = std::env::args_os().collect();
    let command = args.get(1).and_then(|s| s.to_str());
    match command {
        Some("install-service") => {
            let config = option_value(&args, "--config")
                .map(PathBuf::from)
                .unwrap_or_else(default_service_config_path);
            install_service(&config)?;
            println!("Installed Windows service '{SERVICE_DISPLAY_NAME}'.");
            println!("Config: {}", config.display());
            println!("Start with: sc.exe start {SERVICE_NAME}");
            Ok(true)
        }
        Some("uninstall-service") => {
            uninstall_service()?;
            println!("Removed Windows service '{SERVICE_DISPLAY_NAME}'.");
            Ok(true)
        }
        Some("run-service") => {
            service_dispatcher::start(SERVICE_NAME, ffi_service_main)?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn option_value(args: &[OsString], name: &str) -> Option<OsString> {
    args.windows(2)
        .find(|pair| pair[0] == OsStr::new(name))
        .map(|pair| pair[1].clone())
}

fn default_service_config_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("config.toml")
}

fn install_service(config_path: &Path) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )?;
    let executable_path = std::env::current_exe()?;
    let service_info = ServiceInfo {
        name: OsString::from(SERVICE_NAME),
        display_name: OsString::from(SERVICE_DISPLAY_NAME),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path,
        launch_arguments: vec![
            OsString::from("run-service"),
            OsString::from("--config"),
            config_path.as_os_str().to_os_string(),
        ],
        dependencies: vec![],
        account_name: None,
        account_password: None,
    };
    let service = manager.create_service(
        &service_info,
        ServiceAccess::CHANGE_CONFIG
            | ServiceAccess::START
            | ServiceAccess::STOP
            | ServiceAccess::QUERY_STATUS
            | ServiceAccess::DELETE,
    )?;
    let _ = service.set_description(
        "WebSocket/serial control bridge for AOR AR-DV1, AR-DV3 and AR-DV10 receivers.",
    );
    Ok(())
}

fn uninstall_service() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    let service = manager.open_service(
        SERVICE_NAME,
        ServiceAccess::STOP | ServiceAccess::QUERY_STATUS | ServiceAccess::DELETE,
    )?;

    if let Ok(status) = service.query_status() {
        if status.current_state != ServiceState::Stopped {
            let _ = service.stop();
            for _ in 0..30 {
                std::thread::sleep(Duration::from_millis(200));
                if service
                    .query_status()
                    .map(|s| s.current_state == ServiceState::Stopped)
                    .unwrap_or(false)
                {
                    break;
                }
            }
        }
    }
    Ok(service.delete()?)
}

fn service_main(arguments: Vec<OsString>) {
    if let Err(error) = run_service(arguments) {
        eprintln!("Windows service failed: {error}");
    }
}

fn run_service(arguments: Vec<OsString>) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let event_handler = move |control_event| -> ServiceControlHandlerResult {
        match control_event {
            ServiceControl::Stop | ServiceControl::Shutdown => {
                let _ = stop_tx.send(());
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        }
    };

    let status_handle = service_control_handler::register(SERVICE_NAME, event_handler)?;
    status_handle.set_service_status(ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: ServiceState::StartPending,
        controls_accepted: ServiceControlAccept::empty(),
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 0,
        wait_hint: Duration::from_secs(10),
        process_id: None,
    })?;

    let process_args: Vec<OsString> = std::env::args_os().collect();
    let config_path = option_value(&process_args, "--config")
        .or_else(|| option_value(&arguments, "--config"))
        .map(PathBuf::from)
        .unwrap_or_else(default_service_config_path);
    let config = Config::from_file(&config_path).map_err(std::io::Error::other)?;
    init_logging(&config);

    status_handle.set_service_status(ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: ServiceState::Running,
        controls_accepted: ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 0,
        wait_hint: Duration::default(),
        process_id: None,
    })?;

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(app::run(config, async move {
        let _ = tokio::task::spawn_blocking(move || stop_rx.recv()).await;
    }))?;

    status_handle.set_service_status(ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: ServiceState::Stopped,
        controls_accepted: ServiceControlAccept::empty(),
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 0,
        wait_hint: Duration::default(),
        process_id: None,
    })?;
    Ok(())
}
