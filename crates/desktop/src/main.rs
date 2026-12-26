//! The desktop app: a window and a menu bar icon around the same page a
//! browser would show.
//!
//! It keeps no data and holds no secrets. It drives the `portable` program
//! bundled beside it, which runs the background service that AI apps talk to.
//! The page gets no access to the app: memories are written by AI agents, so
//! the page is treated as untrusted here too.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod menu;
mod update;

use anyhow::{Context, Result, bail};
use std::{
    process::Command,
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{
    AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent, Wry,
    image::Image,
    tray::TrayIconBuilder,
    webview::{NewWindowResponse, PageLoadEvent},
};
use tauri_plugin_autostart::ManagerExt;

const WINDOW: &str = "main";
/// Passed at login, when only the icon should appear.
const HIDDEN: &str = "--hidden";

#[derive(Default)]
struct State {
    /// The page we show while starting, and where Portable itself is.
    splash: Mutex<Option<Url>>,
    portable: Mutex<Option<Url>>,
    last_sign_in: Mutex<Option<Instant>>,
}

fn main() {
    let app = tauri::Builder::default()
        // First, so that a second copy leaves before doing anything.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show(app)))
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .arg(HIDDEN)
                .app_name("Portable")
                .build(),
        )
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(State::default())
        .manage(update::Updates::default())
        .setup(|app| {
            let app = app.handle();
            start_at_login_by_default(app);
            add_icon(app)?;
            update::watch(app);
            let quiet = update::was_quiet(app);
            if quiet || std::env::args().any(|a| a == HIDDEN) {
                #[cfg(target_os = "macos")]
                app.set_activation_policy(tauri::ActivationPolicy::Accessory)?;
                // An update may have arrived since the service was installed.
                std::thread::spawn(|| portable(&["install", "--if-needed"]));
            } else {
                show(app);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("the app is configured correctly");
    app.run(|app, event| match event {
        // Closing the window leaves the icon. Quitting is a choice in its menu.
        RunEvent::WindowEvent {
            event: WindowEvent::CloseRequested { api, .. },
            ..
        } => {
            api.prevent_close();
            hide(app);
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => show(app),
        _ => {}
    });
}

fn add_icon(app: &AppHandle) -> tauri::Result<()> {
    let updates = update::settings(app);
    let checked = menu::Checked {
        login: app.autolaunch().is_enabled().unwrap_or(false),
        daily: updates.daily,
        automatic: updates.automatic,
    };
    // macOS recolors a plain shape to suit the menu bar. Elsewhere, use color.
    let image = if cfg!(target_os = "macos") {
        Image::from_bytes(include_bytes!("../icons/menu-bar.png"))?
    } else {
        Image::from_bytes(include_bytes!("../icons/32x32.png"))?
    };
    let icon = TrayIconBuilder::new()
        .icon(image)
        .icon_as_template(true)
        .tooltip("Portable")
        .on_menu_event(|app, event| match event.id().as_ref() {
            menu::OPEN => show(app),
            menu::UPDATE => update::asked(app),
            menu::DAILY => update::toggle_daily(app),
            menu::AUTOMATIC => update::toggle_automatic(app),
            menu::LOGIN => {
                let start = app.autolaunch();
                let wanted = !start.is_enabled().unwrap_or(false);
                let _ = if wanted {
                    start.enable()
                } else {
                    start.disable()
                };
                // Show what is true, even if that didn't work.
                let is = start.is_enabled().unwrap_or(false);
                menu::change(app, menu::Change::Login(is));
            }
            menu::QUIT => app.exit(0),
            _ => {}
        })
        .build(app)?;
    menu::attach(&icon, checked)
}

/// Once, so that turning it off lasts.
fn start_at_login_by_default(app: &AppHandle) {
    let Ok(folder) = app.path().app_config_dir() else {
        return;
    };
    let asked = folder.join("start-at-login-was-set");
    if asked.exists() || !is_installed() {
        return;
    }
    if app.autolaunch().enable().is_ok() {
        let _ = std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(asked, ""));
    }
}

/// Not when run from a disk image or a build folder, which won't be there at
/// the next login.
fn is_installed() -> bool {
    !cfg!(debug_assertions)
        && (!cfg!(target_os = "macos")
            || std::env::current_exe().is_ok_and(|p| {
                p.starts_with("/Applications")
                    || std::env::home_dir().is_some_and(|h| p.starts_with(h.join("Applications")))
            }))
}

fn show(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
    let window = match app.get_webview_window(WINDOW) {
        Some(window) => window,
        None => match create(app) {
            Ok(window) => {
                start(app);
                window
            }
            Err(e) => {
                eprintln!("could not open a window: {e}");
                return;
            }
        },
    };
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
}

fn hide(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.hide();
    }
    // Leaves the Dock too, so it looks as closed as it is.
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
}

fn create(app: &AppHandle) -> tauri::Result<WebviewWindow<Wry>> {
    let visiting = app.clone();
    let window = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::App("index.html".into()))
        .title("Portable")
        .inner_size(1180.0, 780.0)
        .min_inner_size(420.0, 480.0)
        .prevent_overflow()
        .center()
        // Tells the page it is here rather than in a browser. Nothing more.
        .initialization_script("window.portableApp = true;")
        .on_navigation(move |url| allow(&visiting, url))
        .on_new_window(|url, _| {
            // Memories can hold links to our own addresses too. Only the page
            // itself may use those, and it never opens them in a new window.
            browse(&url);
            NewWindowResponse::Deny
        })
        .on_page_load(|window, page| {
            if page.event() == PageLoadEvent::Finished {
                // A page that has just loaded has nothing unsaved yet.
                update::set_unsaved(window.app_handle(), false);
                update::tell_page(window.app_handle());
            }
        })
        .build()?;
    *app.state::<State>().splash.lock().unwrap() = window.url().ok();
    Ok(window)
}

/// The window only ever shows our own pages. Other links go to the browser.
fn allow(app: &AppHandle, url: &Url) -> bool {
    if url.scheme() == "portable" {
        match url.path() {
            "retry" => start(app),
            "sign-in" => sign_in(app),
            "update" => update::install(app, false),
            "always-update" => update::always(app),
            "unsaved" => update::set_unsaved(app, true),
            "saved" => update::set_unsaved(app, false),
            _ => {}
        }
        return false;
    }
    let state = app.state::<State>();
    let same = |known: &Mutex<Option<Url>>| {
        known.lock().unwrap().as_ref().is_some_and(|k| {
            (k.scheme(), k.host_str(), k.port()) == (url.scheme(), url.host_str(), url.port())
        })
    };
    // Tauri's own scheme serves only the files built into this app.
    let built_in = url.scheme() == "tauri" || url.host_str() == Some("tauri.localhost");
    if built_in || url.as_str() == "about:blank" || same(&state.splash) || same(&state.portable) {
        return true;
    }
    browse(url);
    false
}

fn browse(url: &Url) {
    // Never hand the system a scheme that could launch something else.
    if matches!(url.scheme(), "http" | "https" | "mailto") {
        let _ = open::that_detached(url.as_str());
    }
}

/// Starts the service if needed, then shows Portable or explains what's wrong.
fn start(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<State>();
        let destination = portable(&["install", "--if-needed"])
            .and_then(|_| portable(&["open", "--print"]))
            .and_then(|link| Ok(Url::parse(link.trim())?));
        let url = match destination {
            Ok(url) => {
                *state.portable.lock().unwrap() = Some(url.clone());
                Some(url)
            }
            Err(e) => state.splash.lock().unwrap().clone().map(|mut url| {
                // This escapes everything the page needs escaped, except this.
                url.set_fragment(Some(&format!("{e:#}").replace('%', "%25")));
                url
            }),
        };
        if let (Some(window), Some(url)) = (app.get_webview_window(WINDOW), url) {
            let _ = window.navigate(url);
        }
    });
}

/// Sessions end when the service restarts. The page asks for a new one.
fn sign_in(app: &AppHandle) {
    let app_state = app.state::<State>();
    let mut last = app_state.last_sign_in.lock().unwrap();
    let recent = last.is_some_and(|at| at.elapsed() < Duration::from_secs(2));
    *last = Some(Instant::now());
    drop(last);
    let app = app.clone();
    std::thread::spawn(move || {
        if recent {
            // Something is wrong. Keep trying, but gently.
            std::thread::sleep(Duration::from_secs(2));
        }
        start(&app);
    });
}

/// Runs the bundled program and returns what it printed.
fn portable(arguments: &[&str]) -> Result<String> {
    let program = std::env::current_exe()?
        .with_file_name(format!("portable{}", std::env::consts::EXE_SUFFIX));
    let mut command = Command::new(&program);
    command.args(arguments);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command
        .output()
        .with_context(|| format!("running {}", program.display()))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        bail!("{}", said.trim().trim_start_matches("error: "));
    }
    Ok(String::from_utf8(output.stdout)?)
}
