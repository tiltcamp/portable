//! The desktop app: a window and a menu bar icon around the same page a
//! browser would show.
//!
//! It keeps no data and holds no secrets. It drives the `portable` program
//! bundled beside it, which runs the background service that AI apps talk to.
//! The page gets no access to the app: memories are written by AI agents, so
//! the page is treated as untrusted here too.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::{Context, Result, bail};
use std::{
    process::Command,
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{
    AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent, Wry, image::Image, tray::TrayIconBuilder, webview::NewWindowResponse,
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
        .manage(State::default())
        .setup(|app| {
            let app = app.handle();
            start_at_login_by_default(app);
            add_icon(app)?;
            if std::env::args().any(|a| a == HIDDEN) {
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

const OPEN: (&str, &str) = ("open", "Open Portable");
const LOGIN: (&str, &str) = ("login", "Show This Icon at Login");
const QUIT: (&str, &str) = ("quit", "Quit (Memory Stays On)");

fn add_icon(app: &AppHandle) -> tauri::Result<()> {
    let at_login = app.autolaunch().is_enabled().unwrap_or(false);
    let icon = TrayIconBuilder::new().tooltip("Portable");

    // macOS recolors a plain shape to suit the menu bar. Elsewhere, use color.
    #[cfg(target_os = "macos")]
    let (icon, check_login) = (
        icon.icon(Image::from_bytes(include_bytes!("../icons/menu-bar.png"))?)
            .icon_as_template(true),
        mac_menu::check_login,
    );
    #[cfg(not(target_os = "macos"))]
    let (icon, check_login) = {
        use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
        let item = |(id, text)| MenuItem::with_id(app, id, text, true, None::<&str>);
        let line = || PredefinedMenuItem::separator(app);
        let login = CheckMenuItem::with_id(app, LOGIN.0, LOGIN.1, true, at_login, None::<&str>)?;
        let menu = Menu::with_items(
            app,
            &[&item(OPEN)?, &line()?, &login, &line()?, &item(QUIT)?],
        )?;
        (
            icon.icon(Image::from_bytes(include_bytes!("../icons/32x32.png"))?)
                .menu(&menu),
            move |checked| {
                let _ = login.set_checked(checked);
            },
        )
    };

    let icon = icon
        .on_menu_event(move |app, event| match event.id().as_ref() {
            id if id == OPEN.0 => show(app),
            id if id == LOGIN.0 => {
                let start = app.autolaunch();
                let wanted = !start.is_enabled().unwrap_or(false);
                let _ = if wanted {
                    start.enable()
                } else {
                    start.disable()
                };
                // Show what is true, even if that didn't work.
                check_login(start.is_enabled().unwrap_or(false));
            }
            id if id == QUIT.0 => app.exit(0),
            _ => {}
        })
        .build(app)?;
    #[cfg(target_os = "macos")]
    icon.with_inner_tray_icon(move |icon| mac_menu::attach(icon, at_login))??;
    #[cfg(not(target_os = "macos"))]
    drop(icon);
    Ok(())
}

/// Gives macOS the menu to open by itself.
///
/// Tauri instead waits for a click and then imitates another, which macOS
/// ignores while a full-screen app is showing:
/// <https://github.com/tauri-apps/tray-icon/issues/251>
#[cfg(target_os = "macos")]
mod mac_menu {
    use super::{LOGIN, OPEN, QUIT};
    use muda::{CheckMenuItem, ContextMenu, Menu, MenuItem, PredefinedMenuItem};
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSMenu;
    use std::cell::RefCell;

    thread_local! {
        /// Lives as long as the icon. Menus belong to the main thread.
        static MENU: RefCell<Option<(Menu, CheckMenuItem)>> = const { RefCell::new(None) };
    }

    pub fn attach(icon: &tray_icon::TrayIcon, at_login: bool) -> tauri::Result<()> {
        let main_thread = MainThreadMarker::new().expect("Tauri runs this on the main thread");
        let item = |(id, text)| MenuItem::with_id(id, text, true, None);
        let line = PredefinedMenuItem::separator;
        let login = CheckMenuItem::with_id(LOGIN.0, LOGIN.1, true, at_login, None);
        let menu = Menu::with_items(&[&item(OPEN), &line(), &login, &line(), &item(QUIT)])?;
        if let Some(status_item) = icon.ns_status_item() {
            // Tauri's view over the button would keep the clicks for itself.
            if let Some(button) = status_item.button(main_thread) {
                for view in button.subviews() {
                    if view.class().name().to_bytes() == b"TaoTrayTarget" {
                        view.removeFromSuperview();
                    }
                }
            }
            // SAFETY: `menu` owns this NSMenu and is still alive. The status
            // item then keeps its own reference.
            let ns_menu = unsafe { menu.ns_menu().cast::<NSMenu>().as_ref() };
            status_item.setMenu(ns_menu);
        }
        MENU.set(Some((menu, login)));
        Ok(())
    }

    pub fn check_login(checked: bool) {
        MENU.with_borrow(|menu| {
            if let Some((_, login)) = menu {
                login.set_checked(checked);
            }
        });
    }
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
    let (visiting, opening) = (app.clone(), app.clone());
    let window = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::App("index.html".into()))
        .title("Portable")
        .inner_size(1180.0, 780.0)
        .min_inner_size(420.0, 480.0)
        .prevent_overflow()
        .center()
        // Tells the page it is here rather than in a browser. Nothing more.
        .initialization_script("window.portableApp = true;")
        .on_navigation(move |url| allow(&visiting, url))
        .on_new_window(move |url, _| {
            if !allow(&opening, &url) {
                return NewWindowResponse::Deny;
            }
            browse(&url);
            NewWindowResponse::Deny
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
