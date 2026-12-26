//! Updates to the app, which then updates the background service it carries.
//!
//! Only packages signed with our own key are installed, and the signature says
//! which version it is for, so an old release can't be passed off as a new one.
//! Checking downloads one public file from GitHub and sends nothing else.

use crate::{WINDOW, is_installed, menu, menu::Change};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
    time::{Duration, SystemTime},
};
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// Linux asks for a password to install anything, so someone must be there.
pub const CAN_BE_AUTOMATIC: bool = !cfg!(target_os = "linux");
/// Names a file to read instead of GitHub's, for trying a release before it is
/// out. The package it describes still needs our signature.
const TEST: &str = "PORTABLE_TEST_UPDATE";
/// Left behind for the new version, so that it starts as quietly as we stopped.
const QUIETLY: &str = "updated-quietly";

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub daily: bool,
    pub automatic: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            daily: true,
            automatic: false,
        }
    }
}

#[derive(Default)]
pub struct Updates {
    found: Mutex<Option<Update>>,
    problem: Mutex<Option<String>>,
    checking: AtomicBool,
    installing: AtomicBool,
    /// The page has edits that a restart would lose.
    unsaved: AtomicBool,
}

fn file(app: &AppHandle, name: &str) -> Option<PathBuf> {
    Some(app.path().app_config_dir().ok()?.join(name))
}

pub fn settings(app: &AppHandle) -> Settings {
    let mut settings: Settings = file(app, "updates.json")
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default();
    settings.automatic &= CAN_BE_AUTOMATIC;
    settings
}

/// Then shows what was really saved.
fn set(app: &AppHandle, edit: impl FnOnce(&mut Settings)) {
    let mut wanted = settings(app);
    edit(&mut wanted);
    if let (Some(path), Ok(raw)) = (file(app, "updates.json"), serde_json::to_vec(&wanted)) {
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        let _ = std::fs::write(path, raw);
    }
    let saved = settings(app);
    menu::change(app, Change::Daily(saved.daily));
    menu::change(app, Change::Automatic(saved.automatic));
}

pub fn toggle_daily(app: &AppHandle) {
    set(app, |s| s.daily = !s.daily);
}

pub fn toggle_automatic(app: &AppHandle) {
    set(app, |s| s.automatic = !s.automatic);
}

/// From the page: install this one, and the next ones without asking.
pub fn always(app: &AppHandle) {
    set(app, |s| s.automatic = true);
    install(app, false);
}

pub fn set_unsaved(app: &AppHandle, unsaved: bool) {
    app.state::<Updates>().unsaved.store(unsaved, SeqCst);
}

/// Whether an update restarted us while nobody was looking.
pub fn was_quiet(app: &AppHandle) -> bool {
    file(app, QUIETLY).is_some_and(|path| std::fs::remove_file(path).is_ok())
}

pub fn watch(app: &AppHandle) {
    if !is_installed() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        // Let everything else start first.
        std::thread::sleep(Duration::from_secs(30));
        let mut checked: Option<SystemTime> = None;
        loop {
            let settings = settings(&app);
            // By the clock on the wall, as timers stop while a computer sleeps.
            let due = checked.is_none_or(|at| at.elapsed().map_or(true, |past| past >= DAY));
            if settings.daily && due {
                checked = Some(SystemTime::now());
                check(&app);
            }
            let updates = app.state::<Updates>();
            if settings.automatic
                && updates.found.lock().unwrap().is_some()
                && updates.problem.lock().unwrap().is_none()
                && !updates.unsaved.load(SeqCst)
                && !is_open(&app)
            {
                install(&app, true);
            }
            std::thread::sleep(Duration::from_secs(5 * 60));
        }
    });
}

fn is_open(app: &AppHandle) -> bool {
    app.get_webview_window(WINDOW)
        .is_some_and(|w| w.is_visible().unwrap_or(true))
}

/// The menu's first item: checks, or installs what an earlier check found.
pub fn asked(app: &AppHandle) {
    let updates = app.state::<Updates>();
    if updates.found.lock().unwrap().is_none() {
        let app = app.clone();
        std::thread::spawn(move || check(&app));
    } else if updates.unsaved.load(SeqCst) {
        // The page explains what is in the way.
        crate::show(app);
    } else {
        install(app, false);
    }
}

fn check(app: &AppHandle) {
    let updates = app.state::<Updates>();
    if updates.checking.swap(true, SeqCst) {
        return;
    }
    menu::change(app, Change::Update("Checking…".into()));
    let result = if is_installed() {
        tauri::async_runtime::block_on(find(app))
    } else {
        Ok(None)
    };
    let text = match &result {
        Ok(Some(update)) => format!("Update to {}", update.version),
        Ok(None) => format!("Up to Date ({})", app.package_info().version),
        Err(_) => "Couldn't Check. Try Again".into(),
    };
    menu::change(app, Change::Update(text));
    if let Ok(found) = result {
        *updates.found.lock().unwrap() = found;
        *updates.problem.lock().unwrap() = None;
    }
    updates.checking.store(false, SeqCst);
    tell_page(app);
}

async fn find(app: &AppHandle) -> anyhow::Result<Option<Update>> {
    // The updater does this only when it asks GitHub, yet every download needs
    // it. An error means it was already done.
    #[allow(deprecated, reason = "it is the one the updater itself uses")]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let builder = app.updater_builder().timeout(Duration::from_secs(30));
    let mut update = if let Some(file) = std::env::var_os(TEST) {
        let release = serde_json::from_slice(&std::fs::read(file)?)?;
        let updater = builder.version_comparator(|_, _| true).build()?;
        updater.restore_update(release)?
    } else {
        builder.build()?.check().await?
    };
    if let Some(update) = &mut update {
        update.timeout = Some(Duration::from_secs(15 * 60));
    }
    Ok(update)
}

pub fn install(app: &AppHandle, quietly: bool) {
    let updates = app.state::<Updates>();
    let Some(update) = updates.found.lock().unwrap().clone() else {
        return;
    };
    if updates.installing.swap(true, SeqCst) {
        return;
    }
    *updates.problem.lock().unwrap() = None;
    let app = app.clone();
    std::thread::spawn(move || {
        menu::change(
            &app,
            Change::Update(format!("Updating to {}…", update.version)),
        );
        tell_page(&app);
        let result = tauri::async_runtime::block_on(async {
            let package = update.download(|_, _| {}, || {}).await?;
            // On Windows, installing ends this process.
            if quietly && let Some(path) = file(&app, QUIETLY) {
                let _ = std::fs::create_dir_all(path.parent().unwrap());
                let _ = std::fs::write(path, "");
            }
            update.install(package)
        });
        match result {
            Ok(()) => app.request_restart(),
            Err(e) => {
                was_quiet(&app);
                let updates = app.state::<Updates>();
                *updates.problem.lock().unwrap() = Some(e.to_string());
                updates.installing.store(false, SeqCst);
                let retry = format!("Try Updating to {} Again", update.version);
                menu::change(&app, Change::Update(retry));
                tell_page(&app);
            }
        }
    });
}

/// The page can't ask the app anything, so it is told. It learns only this.
pub fn tell_page(app: &AppHandle) {
    let Some(window) = app.get_webview_window(WINDOW) else {
        return;
    };
    let updates = app.state::<Updates>();
    let state = updates.found.lock().unwrap().as_ref().map(|update| {
        serde_json::json!({
            "version": update.version,
            "installing": updates.installing.load(SeqCst),
            "problem": *updates.problem.lock().unwrap(),
            "canBeAutomatic": CAN_BE_AUTOMATIC && !settings(app).automatic,
        })
    });
    let state = serde_json::json!(state);
    let _ = window.eval(format!(
        "window.portableUpdate = {state}; dispatchEvent(new Event('portable-update'));"
    ));
}
