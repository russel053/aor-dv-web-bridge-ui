#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    eprintln!("aor-dv-web-bridge-tray is Windows-only");
}

#[cfg(windows)]
fn main() {
    if let Err(error) = win::run() {
        let _ = std::fs::write(
            std::env::temp_dir().join("aor-dv-web-bridge-tray-error.txt"),
            format!("{error}\n"),
        );
    }
}

#[cfg(windows)]
mod win {
    #![allow(unsafe_op_in_unsafe_fn)]
    use std::{
        ffi::OsStr,
        mem::{size_of, zeroed},
        os::windows::ffi::OsStrExt,
        process::Command,
        ptr::{null, null_mut},
        thread::sleep,
        time::Duration,
    };
    use windows_service::{
        service::{ServiceAccess, ServiceState},
        service_manager::{ServiceManager, ServiceManagerAccess},
    };
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW},
            WindowsAndMessaging::{
                AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
                DispatchMessageW, GetCursorPos, GetMessageW, LoadIconW, PostQuitMessage,
                RegisterClassW, SetForegroundWindow, TrackPopupMenu, TranslateMessage,
                CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, IDI_APPLICATION, MF_SEPARATOR, MF_STRING,
                MSG, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_DESTROY, WM_LBUTTONUP,
                WM_RBUTTONUP, WNDCLASSW, WS_OVERLAPPEDWINDOW,
            },
        },
    };

    const SERVICE_NAME: &str = "AorDvWebBridge";
    const TRAY_MESSAGE: u32 = WM_APP + 42;
    const TRAY_ID: u32 = 1;
    const CMD_OPEN: u32 = 1001;
    const CMD_START: u32 = 1002;
    const CMD_RESTART: u32 = 1003;
    const CMD_STOP: u32 = 1004;
    const CMD_EXIT: u32 = 1005;

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        unsafe {
            let instance = GetModuleHandleW(null());
            if instance.is_null() {
                return Err(std::io::Error::last_os_error().into());
            }
            let class_name = wide("AorDvWebBridgeTrayWindow");
            let mut wc: WNDCLASSW = zeroed();
            wc.style = CS_HREDRAW | CS_VREDRAW;
            wc.lpfnWndProc = Some(window_proc);
            wc.hInstance = instance;
            wc.lpszClassName = class_name.as_ptr();
            if RegisterClassW(&wc) == 0 {
                return Err(std::io::Error::last_os_error().into());
            }

            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                wide("AOR DV Web Bridge Tray").as_ptr(),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            );
            if hwnd.is_null() {
                return Err(std::io::Error::last_os_error().into());
            }

            let mut nid: NOTIFYICONDATAW = zeroed();
            nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = TRAY_ID;
            nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            nid.uCallbackMessage = TRAY_MESSAGE;
            nid.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
            copy_tip(&mut nid.szTip, "AOR DV Web Bridge");
            if Shell_NotifyIconW(NIM_ADD, &nid) == 0 {
                return Err(std::io::Error::last_os_error().into());
            }

            let mut msg: MSG = zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            Shell_NotifyIconW(NIM_DELETE, &nid);
        }
        Ok(())
    }

    unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            TRAY_MESSAGE => {
                match lparam as u32 {
                    WM_LBUTTONUP => open_web_ui(),
                    WM_RBUTTONUP => show_menu(hwnd),
                    _ => {}
                }
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    unsafe fn show_menu(hwnd: HWND) {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        append(menu, CMD_OPEN, "開啟 Web 控制台");
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        append(menu, CMD_START, "啟動服務");
        append(menu, CMD_RESTART, "重啟服務");
        append(menu, CMD_STOP, "關閉服務");
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        append(menu, CMD_EXIT, "退出系統匣");

        let mut point = POINT { x: 0, y: 0 };
        GetCursorPos(&mut point);
        SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(menu);

        match command {
            CMD_OPEN => open_web_ui(),
            CMD_START => { if start_service().is_err() { elevate_service_action("Start-Service -Name 'AorDvWebBridge'"); } }
            CMD_RESTART => { if restart_service().is_err() { elevate_service_action("Restart-Service -Name 'AorDvWebBridge' -Force"); } }
            CMD_STOP => { if stop_service().is_err() { elevate_service_action("Stop-Service -Name 'AorDvWebBridge' -Force"); } }
            CMD_EXIT => PostQuitMessage(0),
            _ => {}
        }
    }

    unsafe fn append(menu: *mut core::ffi::c_void, id: u32, text: &str) {
        let text = wide(text);
        AppendMenuW(menu, MF_STRING, id as usize, text.as_ptr());
    }

    fn open_web_ui() {
        let _ = Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", "http://127.0.0.1:8080/"])
            .spawn();
    }


    fn elevate_service_action(script: &str) {
        let escaped = script.replace('\'', "''");
        let command = format!(
            "Start-Process powershell.exe -Verb RunAs -ArgumentList '-NoProfile -ExecutionPolicy Bypass -Command \"{}\"'",
            escaped
        );
        let _ = Command::new("powershell.exe")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &command])
            .spawn();
    }

    fn service() -> windows_service::Result<windows_service::service::Service> {
        let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
        manager.open_service(
            SERVICE_NAME,
            ServiceAccess::START | ServiceAccess::STOP | ServiceAccess::QUERY_STATUS,
        )
    }

    fn start_service() -> windows_service::Result<()> {
        let service = service()?;
        let status = service.query_status()?;
        if status.current_state == ServiceState::Stopped {
            service.start(&[] as &[&OsStr])?;
        }
        Ok(())
    }

    fn stop_service() -> windows_service::Result<()> {
        let service = service()?;
        let status = service.query_status()?;
        if status.current_state != ServiceState::Stopped && status.current_state != ServiceState::StopPending {
            let _ = service.stop()?;
        }
        for _ in 0..40 {
            if service.query_status()?.current_state == ServiceState::Stopped {
                break;
            }
            sleep(Duration::from_millis(250));
        }
        Ok(())
    }

    fn restart_service() -> windows_service::Result<()> {
        stop_service()?;
        start_service()
    }

    fn wide(value: &str) -> Vec<u16> {
        OsStr::new(value).encode_wide().chain(Some(0)).collect()
    }

    fn copy_tip(dst: &mut [u16; 128], text: &str) {
        let src = wide(text);
        let len = src.len().min(dst.len());
        dst[..len].copy_from_slice(&src[..len]);
    }
}
