// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai;
mod commands;
mod state;
mod thumbs;
mod views;

use state::App;
use tauri::Manager;

fn message(text: &str) {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let text = HSTRING::from(text);
    let title = HSTRING::from("ATLAS");
    // SAFETY: both strings outlive the call.
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}

fn main() {
    if tauri::webview_version().is_err() {
        message(
            "ATLAS needs the Microsoft Edge WebView2 Runtime, which this PC does not have.\n\n\
             Install the \"Evergreen\" runtime from developer.microsoft.com/microsoft-edge/webview2 \
             and start the app again.",
        );
        return;
    }
    let workers = thumbs::Pool::start();
    let result = tauri::Builder::default()
        // One instance only, so crash recovery never runs while a change is live.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol("thumb", move |ctx, request, responder| {
            let cache = ctx.app_handle().state::<App>().0.paths.thumbs();
            workers.serve(cache, request, responder);
        })
        .setup(|app| {
            let state = App::open().inspect_err(|e| {
                message(&format!("ATLAS could not open its data folder.\n\n{e:#}"));
            })?;
            app.manage(state.clone());
            // The browser profile goes in the app's data folder, so a portable
            // copy leaves nothing elsewhere on the PC.
            let window = &app.config().app.windows[0];
            tauri::WebviewWindowBuilder::from_config(app.handle(), window)?
                .data_directory(state.0.paths.root.join("webview"))
                .build()?;
            state::background(app.handle().clone(), state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::drives,
            commands::save_settings,
            commands::cancel,
            commands::reveal,
            commands::open_file,
            commands::open_windows,
            views::scan,
            views::summary,
            views::treemap,
            views::folders,
            views::list,
            views::explain,
            views::refresh,
            views::forget_scan,
            views::insight,
            views::history,
            commands::duplicates,
            commands::remove_duplicates,
            commands::presets,
            commands::organise_preview,
            commands::events_preview,
            commands::plan_edit,
            commands::plan_keep_both,
            commands::execute_plan,
            commands::collect_plan,
            commands::batches,
            commands::batch_entries,
            commands::undo,
            commands::cleanup_scan,
            commands::cleanup_run,
            commands::remove_empty_folders,
            commands::library_index,
            commands::library_query,
            commands::library_overview,
            commands::library_similar,
            commands::library_assign,
            commands::events_saved,
            commands::events_save,
            commands::events_delete,
            commands::events_suggest,
            commands::manifest_export,
            commands::manifest_import,
            ai::ai_status,
            ai::ai_download,
            ai::ai_remove,
            ai::ai_import,
            ai::ai_test,
            ai::ai_plan_events,
            ai::ai_explain,
            ai::ai_scene,
            ai::ai_unload,
        ])
        .run(tauri::generate_context!());
    if let Err(e) = result {
        message(&format!("ATLAS could not start.\n\n{e}"));
    }
}
