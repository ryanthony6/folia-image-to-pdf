pub mod convert;
pub mod images;
pub mod pdf;

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use tauri::ipc::Channel;
use tauri::State;

use convert::{ConvertOptions, ConvertResult, Output, Progress};
use images::ImageMeta;

#[derive(Default)]
struct CancelFlag(Arc<AtomicBool>);

/// Reads each image and streams its details and thumbnail back as soon as it's ready.
#[tauri::command]
async fn inspect_images(paths: Vec<String>, on_item: Channel<ImageMeta>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let next = AtomicUsize::new(0);
        let workers = std::thread::available_parallelism().map_or(2, |n| n.get()).min(4);
        std::thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(p) = paths.get(i) else { break };
                    let _ = on_item.send(images::inspect(Path::new(p)));
                });
            }
        });
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn convert_images(
    paths: Vec<String>,
    output: Output,
    options: ConvertOptions,
    on_progress: Channel<Progress>,
    cancel: State<'_, CancelFlag>,
) -> Result<ConvertResult, String> {
    let flag = cancel.0.clone();
    flag.store(false, Ordering::Relaxed);
    tauri::async_runtime::spawn_blocking(move || {
        convert::convert(&paths, &output, &options, &flag, |p| {
            let _ = on_progress.send(p);
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn cancel_conversion(cancel: State<'_, CancelFlag>) {
    cancel.0.store(true, Ordering::Relaxed);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(CancelFlag::default())
        .invoke_handler(tauri::generate_handler![inspect_images, convert_images, cancel_conversion])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
