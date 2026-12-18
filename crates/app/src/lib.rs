pub mod commands;
pub mod drag_detector;
#[cfg(any(windows, test))]
mod drag_gesture;
mod jobs;
mod logging;
mod tray_menu;
mod wheel_window;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::Manager;
use tracing::info;
use vertex_core::Registry;

use commands::*;

struct SingleInstanceGuard {
    #[cfg(windows)]
    handle: isize,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.handle != 0 {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.handle as _);
            }
        }
    }
}

fn acquire_single_instance_guard() -> Option<SingleInstanceGuard> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
        use windows_sys::Win32::System::Threading::CreateMutexW;

        #[cfg(not(test))]
        let name = "Local\\ConvertTrendSingleInstanceMutex\0";
        // Tests must exercise exclusion without colliding with a running app
        // or another test binary on the developer's desktop.
        #[cfg(test)]
        let name = format!(
            "Local\\ConvertTrendSingleInstanceMutex-Test-{}\0",
            std::process::id()
        );
        let name: Vec<u16> = name.encode_utf16().collect();
        let handle = CreateMutexW(std::ptr::null(), 1, name.as_ptr());
        if handle.is_null() {
            return None;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(handle);
            return None;
        }
        Some(SingleInstanceGuard {
            handle: handle as isize,
        })
    }
    #[cfg(not(windows))]
    {
        Some(SingleInstanceGuard {})
    }
}

/// Passed only by the Windows sign-in entry, so a login start stays quiet in
/// the tray while a launch by the user shows the app.
const AUTOSTART_ARG: &str = "--autostart";
#[cfg(windows)]
const SHOW_EVENT_NAME: &str = "Local\\ConvertTrendShowSettings\0";

static OPEN_SETTINGS_ON_LOAD: AtomicBool = AtomicBool::new(false);

/// Asked once by the frontend after its listeners exist; an event emitted
/// from setup would arrive before the page can hear it.
#[tauri::command]
fn take_launch_settings() -> bool {
    OPEN_SETTINGS_ON_LOAD.swap(false, Ordering::SeqCst)
}

/// A second launch exits at once, so it asks the running instance to show up.
#[cfg(windows)]
fn signal_running_instance() {
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
        let name: Vec<u16> = SHOW_EVENT_NAME.encode_utf16().collect();
        let handle = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
        if !handle.is_null() {
            SetEvent(handle);
            CloseHandle(handle);
        }
    }
}

#[cfg(windows)]
fn watch_show_requests(app: tauri::AppHandle) {
    std::thread::spawn(move || unsafe {
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};
        let name: Vec<u16> = SHOW_EVENT_NAME.encode_utf16().collect();
        let handle = CreateEventW(std::ptr::null(), 0, 0, name.as_ptr());
        if handle.is_null() {
            return;
        }
        while WaitForSingleObject(handle, INFINITE) == WAIT_OBJECT_0 {
            if drag_detector::get_is_converting() {
                continue;
            }
            if let Err(error) = tray_menu::open_settings(&app) {
                tracing::warn!(%error, "Could not show settings for a second launch");
            }
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let Some(_instance_guard) = acquire_single_instance_guard() else {
        #[cfg(windows)]
        signal_running_instance();
        return;
    };
    OPEN_SETTINGS_ON_LOAD.store(
        !std::env::args().any(|arg| arg == AUTOSTART_ARG),
        Ordering::SeqCst,
    );

    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(logging::RedactedWriter::default)
        .init();
    info!("Initializing Convert Trend");

    let state = AppState {
        registry: Arc::new(Registry::default()),
        jobs: Arc::new(jobs::Jobs::new(
            std::thread::available_parallelism()
                .map(|n| (n.get() / 2).clamp(1, 4))
                .unwrap_or(1),
        )),
    };

    tauri::Builder::default()
        .manage(state)
        .on_webview_event(|webview, event| {
            #[cfg(windows)]
            if webview.label() == "main" {
                let tauri::WebviewEvent::DragDrop(event) = event else { return; };
                drag_detector::on_native_drag_event(webview.app_handle(), event);
            }
            #[cfg(not(windows))]
            let _ = (webview, event);
        })
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .arg(AUTOSTART_ARG)
                .build(),
        )
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        // Downloads are checked against the public key in tauri.conf.json
        // before anything runs; the installer then updates silently.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            detect_file,
            get_input_formats,
            get_available_targets,
            get_batch_info,
            convert_file,
            cancel_job,
            reveal_in_explorer,
            hide_wheel_window,
            force_hide_wheel_window,
            set_window_passthrough,
            set_converting_state,
            set_app_language,
            set_drag_modifier,
            tray_menu::get_tray_state,
            tray_menu::tray_action,
            center_window,
            prepare_settings_window,
            restore_wheel_window,
            take_launch_settings,
        ])
        .setup(|app| {
            #[cfg(debug_assertions)]
            {
                use tauri_plugin_autostart::ManagerExt;
                if let Ok(true) = app.autolaunch().is_enabled() {
                    let _ = app.autolaunch().disable();
                }
            }

            tray_menu::setup(app)?;

            // Hidden native windows already let mouse input reach the desktop.
            if let Some(window) = app.get_webview_window("main") {
                wheel_window::initialize(&window).map_err(std::io::Error::other)?;
                wheel_window::hide(&window).map_err(std::io::Error::other)?;

                #[cfg(target_os = "macos")]
                {
                    use window_vibrancy::{apply_vibrancy, NSVisualEffectMaterial};
                    let _ = apply_vibrancy(&window, NSVisualEffectMaterial::HudWindow, None, None);
                }
            }

            // Start global Ctrl+Drag watcher thread
            drag_detector::start_drag_detector(app.handle().clone());
            #[cfg(windows)]
            watch_show_requests(app.handle().clone());

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while initializing Convert Trend")
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
                let jobs = &app.state::<AppState>().jobs;
                match jobs.shutdown() {
                    jobs::Shutdown::Ready => {}
                    jobs::Shutdown::InProgress => api.prevent_exit(),
                    jobs::Shutdown::Wait => {
                        api.prevent_exit();
                        let jobs = Arc::clone(jobs);
                        let app = app.clone();
                        tauri::async_runtime::spawn(async move {
                            jobs.wait_for_shutdown().await;
                            app.exit(code.unwrap_or(0));
                        });
                    }
                }
            }
        });
}

#[cfg(all(test, windows))]
mod tests {
    use super::acquire_single_instance_guard;

    #[test]
    fn single_instance_guard_blocks_second_instance_until_dropped() {
        let first = acquire_single_instance_guard();
        assert!(first.is_some(), "first instance should acquire mutex");
        let second = acquire_single_instance_guard();
        assert!(second.is_none(), "second instance must be blocked");
        drop(first);
        let third = acquire_single_instance_guard();
        assert!(third.is_some(), "instance after drop should acquire mutex");
    }
}
