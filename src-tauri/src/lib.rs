// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

//! snek-studio Tauri backend: thin command layer over [`core::Core`].

pub mod core;
pub mod events;
pub mod hardware;
pub mod runner;
pub mod secrets;
pub mod sessions;
pub mod store;
pub mod target;

use crate::core::{ConnectionInput, Core, Emit};
use crate::sessions::{ArtifactInfo, MergeInput, RegistryRun, StartInput};
use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};

/// Event name the UI listens on for runner output.
pub const RUNNER_EVENT: &str = "runner";

pub const NOTICE: &str = include_str!("../../NOTICE");
pub const LICENSE: &str = include_str!("../../LICENSE");

type Shared<'a> = State<'a, Arc<Core>>;

#[derive(Serialize)]
struct AboutInfo {
    name: &'static str,
    version: &'static str,
    notice: &'static str,
    license: &'static str,
}

#[tauri::command]
fn about() -> AboutInfo {
    AboutInfo { name: "snek-studio", version: env!("CARGO_PKG_VERSION"), notice: NOTICE, license: LICENSE }
}

#[tauri::command]
fn open_about(app: AppHandle) -> Result<(), String> {
    if let Some(w) = app.get_webview_window("about") {
        return w.set_focus().map_err(|e| e.to_string());
    }
    WebviewWindowBuilder::new(&app, "about", WebviewUrl::App("index.html?view=about".into()))
        .title("About snek-studio")
        .inner_size(560.0, 520.0)
        .resizable(false)
        .build()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_settings(core: Shared) -> Value {
    let (cli, workdir) = {
        let store = core.store.lock().unwrap();
        (
            store.get_setting(core::SETTING_CLI).ok().flatten(),
            store.get_setting(core::SETTING_WORKDIR).ok().flatten(),
        )
    };
    serde_json::json!({
        "snek_tune_path": cli.unwrap_or_default(),
        "resolved_cli": core.cli().display().to_string(),
        "workdir": workdir.unwrap_or_default(),
        "resolved_workdir": core.workdir().display().to_string(),
        "data_dir": core.data_dir.display().to_string(),
        "hf_token_set": core.hf_token_set(),
    })
}

#[tauri::command]
fn set_hf_token(core: Shared, token: String) -> Result<(), String> {
    core.set_hf_token(&token)
}

#[tauri::command]
fn set_cli_path(core: Shared, path: String) -> Result<(), String> {
    core.set_cli(&path)
}

#[tauri::command]
fn set_workdir(core: Shared, path: String) -> Result<(), String> {
    core.set_workdir(&path)
}

#[tauri::command]
fn list_connections(core: Shared) -> Result<Vec<store::ConnectionRecord>, String> {
    core.store.lock().unwrap().list_connections()
}

#[tauri::command]
fn save_connection(core: Shared, input: ConnectionInput) -> Result<store::ConnectionRecord, String> {
    core.save_connection(input)
}

#[tauri::command]
fn delete_connection(core: Shared, id: String) -> Result<(), String> {
    core.delete_connection(&id)
}

/// Runs core work that waits for processes or the disk off the main thread.
async fn blocking<T: Send + 'static>(
    core: State<'_, Arc<Core>>,
    f: impl FnOnce(Arc<Core>) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let core = Arc::clone(&core);
    tauri::async_runtime::spawn_blocking(move || f(core)).await.map_err(|e| e.to_string())?
}

fn emitter(app: AppHandle) -> Emit {
    Arc::new(move |p| {
        let _ = app.emit(RUNNER_EVENT, p);
    })
}

#[tauri::command]
async fn check_connection(core: State<'_, Arc<Core>>, id: Option<String>) -> Result<target::Health, String> {
    blocking(core, move |c| c.check(id.as_deref())).await
}

#[tauri::command]
async fn start_job(app: AppHandle, core: State<'_, Arc<Core>>, input: StartInput) -> Result<String, String> {
    blocking(core, move |c| c.start(input, emitter(app))).await
}

#[tauri::command]
async fn cancel_job(core: State<'_, Arc<Core>>, session: String) -> Result<(), String> {
    blocking(core, move |c| c.cancel(&session)).await
}

#[tauri::command]
async fn reattach_run(app: AppHandle, core: State<'_, Arc<Core>>, session: String) -> Result<(), String> {
    blocking(core, move |c| c.reattach(&session, emitter(app))).await
}

#[tauri::command]
async fn registry_runs(core: State<'_, Arc<Core>>) -> Result<Vec<RegistryRun>, String> {
    blocking(core, |c| c.registry()).await
}

#[tauri::command]
async fn attach_run(app: AppHandle, core: State<'_, Arc<Core>>, run_id: String) -> Result<String, String> {
    blocking(core, move |c| c.attach(&run_id, emitter(app))).await
}

#[tauri::command]
async fn merge_adapter(app: AppHandle, core: State<'_, Arc<Core>>, input: MergeInput) -> Result<String, String> {
    blocking(core, move |c| c.merge(input, emitter(app))).await
}

#[tauri::command]
async fn push_run(app: AppHandle, core: State<'_, Arc<Core>>, session: String) -> Result<String, String> {
    blocking(core, move |c| c.push(&session, emitter(app))).await
}

#[tauri::command]
async fn list_artifacts(core: State<'_, Arc<Core>>) -> Result<Vec<ArtifactInfo>, String> {
    blocking(core, |c| c.artifacts()).await
}

#[tauri::command]
fn delete_run(core: Shared, session: String) -> Result<(), String> {
    core.delete_run(&session)
}

#[tauri::command]
fn list_runs(core: Shared, limit: Option<u32>) -> Result<Vec<store::RunRecord>, String> {
    core.store.lock().unwrap().list_runs(limit.unwrap_or(200))
}

#[tauri::command]
fn run_items(core: Shared, session: String) -> Result<Vec<Value>, String> {
    core.store.lock().unwrap().run_items(&session)
}

#[tauri::command]
fn active_runs(core: Shared) -> Vec<String> {
    core.active_sessions()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let store = store::Store::open(&data_dir.join("studio.sqlite3"))?;
            let core = Arc::new(Core::new(store, Box::new(secrets::Keychain), data_dir));
            core.reattach_pending(emitter(app.handle().clone()));
            app.manage(core);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            about,
            open_about,
            get_settings,
            set_cli_path,
            set_workdir,
            list_connections,
            save_connection,
            delete_connection,
            check_connection,
            start_job,
            cancel_job,
            list_runs,
            run_items,
            active_runs,
            set_hf_token,
            reattach_run,
            registry_runs,
            attach_run,
            merge_adapter,
            push_run,
            list_artifacts,
            delete_run,
        ])
        .build(tauri::generate_context!())
        .expect("error while running snek-studio")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                app.state::<Arc<Core>>().shutdown();
            }
        });
}
