use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};
use vertex_core::{detect_format, Availability, Category, Format, Options, Registry};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormatInfo {
    pub format: Format,
    pub label: String,
    pub extension: String,
    pub category: Category,
    pub filename: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetFormatInfo {
    pub format: Format,
    pub label: String,
    pub extension: String,
    pub category: Category,
    pub available: bool,
    pub reason: Option<String>,
    pub notices: Vec<vertex_core::contract::ConversionNotice>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchInfo {
    pub files: Vec<FormatInfo>,
    pub common_targets: Vec<TargetFormatInfo>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProgressPayload<'a> {
    pub job_id: &'a str,
    pub progress: f32, // 0.0 - 1.0
    pub status: &'a str,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConvertResult {
    pub cancelled: bool,
    pub success: bool,
    pub output_path: String,
    pub target_format: Format,
    pub error: Option<String>,
}

pub struct AppState {
    pub registry: Arc<Registry>,
    pub(crate) jobs: Arc<crate::jobs::Jobs>,
}

static IS_ENGLISH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn current_language() -> &'static str {
    if IS_ENGLISH.load(std::sync::atomic::Ordering::Relaxed) {
        "en"
    } else {
        "vi"
    }
}

#[tauri::command]
pub fn set_app_language(language: String) -> Result<(), String> {
    let is_en = match language.as_str() {
        "vi" => false,
        "en" => true,
        _ => return Err("Unsupported language".into()),
    };
    IS_ENGLISH.store(is_en, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub fn set_drag_modifier(key: String) -> Result<(), String> {
    let modifier = crate::drag_detector::DragModifier::parse(&key)
        .ok_or_else(|| "Unsupported drag key".to_string())?;
    crate::drag_detector::set_drag_modifier(modifier);
    Ok(())
}

#[tauri::command]
pub fn get_input_formats(
    state: tauri::State<'_, AppState>,
) -> Vec<vertex_core::contract::FormatDefinition> {
    state.registry.source_formats()
}

fn friendly_error(err: &vertex_core::VertexError) -> String {
    use vertex_core::VertexError;
    match err {
        VertexError::UnrecognizedFormat(_) => {
            "Định dạng tệp chưa được hỗ trợ / Unsupported file format".into()
        }
        VertexError::NoConversionRoute { from, to } => format!(
            "Chưa hỗ trợ chuyển từ {from} sang {to} / Conversion from {from} to {to} is not supported"
        ),
        VertexError::EngineMissing(reason) => reason.clone(),
        VertexError::Timeout => "Quá thời gian chuyển đổi / Conversion timed out".into(),
        VertexError::Cancelled => "Đã hủy chuyển đổi / Conversion cancelled".into(),
        VertexError::Io { source, .. } => match source.kind() {
            std::io::ErrorKind::AlreadyExists => "Tệp đích đã tồn tại / The destination file already exists".into(),
            std::io::ErrorKind::StorageFull => "Ổ đĩa đã đầy / The destination disk is full".into(),
            std::io::ErrorKind::NotFound => "Không tìm thấy tệp / File not found".into(),
            std::io::ErrorKind::PermissionDenied => {
                "Không có quyền truy cập tệp / Permission denied".into()
            }
            _ => "Không thể đọc hoặc ghi tệp / Could not read or write file".into(),
        },
        VertexError::InvalidOutput { format, .. } => format!("Tệp {format} xuất ra không hợp lệ / The converter produced an invalid {format} file"),
        VertexError::Image(_) => {
            "Tệp ảnh bị lỗi hoặc không đọc được / Image file is corrupted or unreadable".into()
        }
        VertexError::InvalidOptions(_) => {
            "Tùy chọn chuyển đổi không hợp lệ / Invalid conversion options".into()
        }
        VertexError::Encoding(msg) => {
            if msg.contains(" / ") {
                msg.clone()
            } else if msg.contains("array of objects") || msg.contains("table row must be an object") {
                "Chỉ hỗ trợ dữ liệu dạng danh sách bảng / Requires tabular list data".into()
            } else if msg.contains("Nested objects and arrays") {
                "Không hỗ trợ dữ liệu lồng nhiều cấp / Nested data is not supported".into()
            } else if msg.contains("Duplicate column names") {
                "Bảng có tên cột bị trùng lặp / Table has duplicate column names".into()
            } else if msg.contains("64 MiB") {
                "Tệp dữ liệu vượt quá giới hạn 64 MB / Data file exceeds the 64 MB limit".into()
            } else {
                "Nội dung tệp không tương thích với định dạng đích / File content is not compatible with the target format".into()
            }
        }
        VertexError::Internal(_) => {
            "Không thể hoàn tất chuyển đổi tệp này / Could not convert this file".into()
        }
    }
}

#[tauri::command]
pub async fn detect_file(path: String) -> Result<FormatInfo, String> {
    tokio::task::spawn_blocking(move || {
        let p = vertex_core::path_utils::ipc_path(&path)?;
        let fmt = detect_format(&p).map_err(|e| friendly_error(&e))?;
        let filename = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string();

        Ok(FormatInfo {
            format: fmt,
            label: fmt.label().to_string(),
            extension: fmt.extension().to_string(),
            category: fmt.category(),
            filename,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_available_targets(
    from: Format,
    path: Option<String>,
    state: tauri::State<'_, AppState>,
) -> Result<Vec<TargetFormatInfo>, String> {
    let registry = state.registry.clone();
    let targets = tokio::task::spawn_blocking(move || match path {
        Some(raw_path) => {
            let p = vertex_core::path_utils::ipc_path(&raw_path)?;
            Ok::<_, String>(registry.available_targets_for_path(from, &p))
        }
        None => Ok(registry.available_targets(from)),
    })
    .await
    .map_err(|e| e.to_string())??;
    let list = targets
        .into_iter()
        .map(|(fmt, avail)| {
            let (available, reason) = match avail {
                Availability::Ok => (true, None),
                Availability::Missing(r) => (false, Some(r)),
            };
            TargetFormatInfo {
                format: fmt,
                label: fmt.label().to_string(),
                extension: fmt.extension().to_string(),
                category: fmt.category(),
                available,
                reason,
                notices: vertex_core::contract::conversion_notice(from, fmt)
                    .into_iter()
                    .collect(),
            }
        })
        .collect();

    Ok(list)
}

#[tauri::command]
pub async fn get_batch_info(
    paths: Vec<String>,
    state: tauri::State<'_, AppState>,
) -> Result<BatchInfo, String> {
    let registry = state.registry.clone();
    tokio::task::spawn_blocking(move || {
        let mut files = Vec::with_capacity(paths.len());
        let mut formats = Vec::with_capacity(paths.len());
        let mut inputs = Vec::with_capacity(paths.len());

        for p_str in &paths {
            let p = vertex_core::path_utils::ipc_path(p_str)?;
            let filename = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("unknown")
                .to_string();
            let fmt =
                detect_format(&p).map_err(|e| format!("{filename}: {}", friendly_error(&e)))?;

            files.push(FormatInfo {
                format: fmt,
                label: fmt.label().to_string(),
                extension: fmt.extension().to_string(),
                category: fmt.category(),
                filename,
            });
            if !formats.contains(&fmt) {
                formats.push(fmt);
            }
            inputs.push((fmt, p));
        }

        let common = registry.batch_targets_for_paths(&inputs);
        let common_targets = common
            .into_iter()
            .map(|(fmt, avail)| {
                let (available, reason) = match avail {
                    Availability::Ok => (true, None),
                    Availability::Missing(r) => (false, Some(r)),
                };
                TargetFormatInfo {
                    format: fmt,
                    label: fmt.label().to_string(),
                    extension: fmt.extension().to_string(),
                    category: fmt.category(),
                    available,
                    reason,
                    notices: formats
                        .iter()
                        .filter_map(|from| vertex_core::contract::conversion_notice(*from, fmt))
                        .fold(Vec::new(), |mut notices, notice| {
                            if !notices.contains(&notice) {
                                notices.push(notice);
                            }
                            notices
                        }),
                }
            })
            .collect();

        Ok(BatchInfo {
            files,
            common_targets,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn convert_file(
    app: AppHandle,
    job_id: String,
    input_path: String,
    target_format: Format,
    options: Option<Options>,
    state: tauri::State<'_, AppState>,
) -> Result<ConvertResult, String> {
    let input = vertex_core::path_utils::ipc_path(&input_path)?;
    let registry = state.registry.clone();
    let mut opts = options.unwrap_or_default().normalized();
    opts.output_dir = opts
        .output_dir
        .as_ref()
        .map(|path| {
            let raw = path
                .to_str()
                .ok_or_else(|| "Output directory must be valid Unicode".to_string())?;
            vertex_core::path_utils::ipc_path(raw)
        })
        .transpose()?;
    let guard = state.jobs.register(&job_id)?;
    let Some(permit) = guard.acquire().await else {
        let _ = app.emit(
            "convert_progress",
            ProgressPayload {
                job_id: &job_id,
                progress: 0.0,
                status: "cancelled",
            },
        );
        return Ok(ConvertResult {
            cancelled: true,
            success: false,
            output_path: String::new(),
            target_format,
            error: None,
        });
    };
    let event_app = app.clone();
    let event_job = job_id.clone();
    let last_emit = std::cell::Cell::new((
        std::time::Instant::now() - std::time::Duration::from_secs(1),
        -1.0f32,
    ));
    let progress = move |p: f32| {
        if !p.is_finite() {
            return;
        }
        let clamped = p.clamp(0.0, 0.99);
        let now = std::time::Instant::now();
        {
            let last = last_emit.get();
            if clamped - last.1 < 0.002
                || now.duration_since(last.0) < std::time::Duration::from_millis(50)
            {
                return;
            }
            last_emit.set((now, clamped));
        }
        let _ = event_app.emit(
            "convert_progress",
            ProgressPayload {
                job_id: &event_job,
                progress: clamped,
                status: "converting",
            },
        );
    };
    let result = tokio::task::spawn_blocking(move || {
        // Ownership follows the actual worker even if the IPC future is dropped.
        let _permit = permit;
        let result = registry.convert(&input, target_format, &opts, &progress, guard.token());
        (guard, result)
    })
    .await;
    let (_guard, result) = match result {
        Ok((guard, result)) => (Some(guard), result),
        Err(error) => (
            None,
            Err(vertex_core::VertexError::Internal(error.to_string())),
        ),
    };
    let (success, cancelled, output_path, error) = match result {
        Ok(path) => (
            true,
            false,
            vertex_core::path_utils::external_path(&path)
                .to_string_lossy()
                .into_owned(),
            None,
        ),
        Err(error) => (
            false,
            matches!(error, vertex_core::VertexError::Cancelled),
            String::new(),
            Some(friendly_error(&error)),
        ),
    };
    let _ = app.emit(
        "convert_progress",
        ProgressPayload {
            job_id: &job_id,
            progress: if success { 1.0 } else { 0.0 },
            status: if success {
                "done"
            } else if cancelled {
                "cancelled"
            } else {
                "error"
            },
        },
    );
    Ok(ConvertResult {
        success,
        cancelled,
        output_path,
        target_format,
        error,
    })
}

#[tauri::command]
pub async fn cancel_job(job_id: String, state: tauri::State<'_, AppState>) -> Result<bool, String> {
    Ok(state.jobs.cancel(&job_id))
}

#[tauri::command]
pub fn reveal_in_explorer(path: String) -> Result<(), String> {
    let p = vertex_core::path_utils::ipc_path(&path)?;
    let safe_path = vertex_core::security::SafeLauncher::sanitize_explorer_path(&p)?;

    tauri_plugin_opener::reveal_item_in_dir(&safe_path)
        .map_err(|e| format!("Failed to reveal file: {e}"))
}

// Native input/visibility changes and their generation checks must execute in
// one UI-thread operation. A check on a worker followed by a queued hide can
// otherwise act on a newer Settings window.
async fn on_main_window(
    app: AppHandle,
    action: impl FnOnce(tauri::WebviewWindow) -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let ui_app = app.clone();
    app.run_on_main_thread(move || {
        let result = match ui_app.get_webview_window("main") {
            Some(window) => action(window),
            None => Err("Main window is unavailable".into()),
        };
        let _ = sender.send(result);
    })
    .map_err(|e| e.to_string())?;
    receiver.await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn hide_wheel_window(app: AppHandle, generation: u32) -> Result<(), String> {
    on_main_window(app, move |win| {
        if crate::drag_detector::settings_open() || generation != crate::wheel_window::generation()
        {
            return Ok(());
        }
        crate::wheel_window::hide(&win)
    })
    .await
}

#[tauri::command]
pub async fn force_hide_wheel_window(app: AppHandle) -> Result<(), String> {
    on_main_window(app, |win| {
        if crate::drag_detector::settings_open() {
            return Ok(());
        }
        crate::wheel_window::hide(&win)
    })
    .await
}

#[tauri::command]
pub fn set_converting_state(converting: bool) {
    crate::drag_detector::set_is_converting(converting);
}

/// Compatibility endpoint for frontend capture requests. Visible windows always
/// capture input; hiding the HWND is the only way to pass input to the desktop.
#[tauri::command]
pub async fn set_window_passthrough(app: AppHandle, passthrough: bool) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("main") {
        if crate::wheel_window::is_native_configured(&win) {
            return Ok(());
        }
    }
    on_main_window(app, move |win| {
        crate::wheel_window::set_passthrough(&win, passthrough)
    })
    .await
}

/// Center the main window on the screen
#[tauri::command]
pub fn center_window(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("main") {
        win.center().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Prepare window for settings: clear passthrough, resize with 80px margins, center, show, and focus
#[tauri::command]
pub async fn prepare_settings_window(app: AppHandle) -> Result<(), String> {
    on_main_window(app, |win| {
        crate::wheel_window::invalidate_close();
        let monitor = win.current_monitor().map_err(|e| e.to_string())?;
        let (width, height) = monitor
            .map(|m| {
                let work = m.work_area();
                (
                    1080.0f64.min(f64::from(work.size.width) / m.scale_factor()),
                    780.0f64.min(f64::from(work.size.height) / m.scale_factor()),
                )
            })
            .unwrap_or((1080.0, 780.0));
        win.set_size(tauri::LogicalSize::new(width, height))
            .map_err(|e| e.to_string())?;
        crate::wheel_window::show(&win, None, true)?;
        crate::drag_detector::set_settings_open(true);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn restore_wheel_window(app: AppHandle) -> Result<(), String> {
    crate::drag_detector::set_settings_open(false);
    on_main_window(app, |win| {
        crate::drag_detector::set_settings_open(false);
        crate::wheel_window::invalidate_close();
        crate::wheel_window::hide(&win)?;
        win.set_size(tauri::LogicalSize::new(480.0, 480.0))
            .map_err(|e| e.to_string())?;
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn job_lifetime_preserves_busy_state_and_cleans_up_after_a_panic() {
        crate::drag_detector::set_is_converting(false);
        let jobs = Arc::new(crate::jobs::Jobs::new(1));
        let first = jobs.register("first").unwrap();
        let second = jobs.register("second").unwrap();
        assert!(jobs.register("second").is_err());
        drop(first);
        crate::drag_detector::set_is_converting(false);
        assert!(crate::drag_detector::get_is_converting());
        let result = std::panic::catch_unwind(|| {
            let _second = second;
            panic!("test worker unwind");
        });
        assert!(result.is_err());
        assert!(matches!(jobs.shutdown(), crate::jobs::Shutdown::Ready));
        assert!(!crate::drag_detector::get_is_converting());
        let jobs = Arc::new(crate::jobs::Jobs::new(1));
        let running = jobs.register("active").unwrap();
        let permit = running.acquire().await.unwrap();
        let waiting: Vec<_> = (0..32)
            .map(|n| jobs.register(&n.to_string()).unwrap())
            .collect();
        assert!(jobs.register("overflow").is_err());
        assert!(jobs.cancel("0"));
        assert!(waiting[0].acquire().await.is_none());
        assert!(matches!(jobs.shutdown(), crate::jobs::Shutdown::Wait));
        assert!(matches!(jobs.shutdown(), crate::jobs::Shutdown::InProgress));
        assert!(jobs.register("late").is_err());
        assert!(running.token().is_cancelled());
        drop(waiting);
        drop(permit);
        drop(running);
        jobs.wait_for_shutdown().await;
        assert!(matches!(jobs.shutdown(), crate::jobs::Shutdown::Ready));
    }
}
