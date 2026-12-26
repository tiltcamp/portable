//! The menu behind the icon.

use tauri::AppHandle;

pub const OPEN: &str = "open";
pub const UPDATE: &str = "update";
pub const DAILY: &str = "daily";
pub const AUTOMATIC: &str = "automatic";
pub const LOGIN: &str = "login";
pub const QUIT: &str = "quit";

const OPEN_TEXT: &str = "Open Portable";
const UPDATES_TEXT: &str = "Updates";
const UPDATE_TEXT: &str = "Check Now";
const DAILY_TEXT: &str = "Check Every Day";
const AUTOMATIC_TEXT: &str = "Install Automatically";
const LOGIN_TEXT: &str = "Show This Icon at Login";
const QUIT_TEXT: &str = "Quit (Memory Stays On)";

/// What is checked when the menu is made.
#[derive(Clone, Copy)]
pub struct Checked {
    pub login: bool,
    pub daily: bool,
    pub automatic: bool,
}

/// Something in the menu that needs to look different.
pub enum Change {
    Login(bool),
    Daily(bool),
    Automatic(bool),
    Update(String),
}

pub fn change(app: &AppHandle, change: Change) {
    #[cfg(target_os = "macos")]
    let _ = app.run_on_main_thread(move || platform::change(change));
    #[cfg(not(target_os = "macos"))]
    platform::change(app, change);
}

pub use platform::attach;

/// Gives macOS the menu to open by itself.
///
/// Tauri instead waits for a click and then imitates another, which macOS
/// ignores while a full-screen app is showing:
/// <https://github.com/tauri-apps/tray-icon/issues/251>
#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use muda::{CheckMenuItem, ContextMenu, Menu, MenuItem, PredefinedMenuItem, Submenu};
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSMenu;
    use std::cell::RefCell;
    use tauri::tray::TrayIcon;

    struct Items {
        /// Lives as long as the icon.
        _menu: Menu,
        update: MenuItem,
        daily: CheckMenuItem,
        automatic: CheckMenuItem,
        login: CheckMenuItem,
    }

    thread_local! {
        /// Menus belong to the main thread.
        static ITEMS: RefCell<Option<Items>> = const { RefCell::new(None) };
    }

    pub fn attach(icon: &TrayIcon, checked: Checked) -> tauri::Result<()> {
        icon.with_inner_tray_icon(move |icon| make(icon, checked))?
    }

    fn make(icon: &tray_icon::TrayIcon, checked: Checked) -> tauri::Result<()> {
        let main_thread = MainThreadMarker::new().expect("Tauri runs this on the main thread");
        let item = |id, text| MenuItem::with_id(id, text, true, None);
        let check = |id, text, on| CheckMenuItem::with_id(id, text, true, on, None);
        let line = PredefinedMenuItem::separator;
        let update = item(UPDATE, UPDATE_TEXT);
        let daily = check(DAILY, DAILY_TEXT, checked.daily);
        let automatic = check(AUTOMATIC, AUTOMATIC_TEXT, checked.automatic);
        let login = check(LOGIN, LOGIN_TEXT, checked.login);
        let updates =
            Submenu::with_items(UPDATES_TEXT, true, &[&update, &line(), &daily, &automatic])?;
        let menu = Menu::with_items(&[
            &item(OPEN, OPEN_TEXT),
            &line(),
            &updates,
            &login,
            &line(),
            &item(QUIT, QUIT_TEXT),
        ])?;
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
        ITEMS.set(Some(Items {
            _menu: menu,
            update,
            daily,
            automatic,
            login,
        }));
        Ok(())
    }

    pub fn change(change: Change) {
        ITEMS.with_borrow(|items| {
            let Some(items) = items else { return };
            match change {
                Change::Login(on) => items.login.set_checked(on),
                Change::Daily(on) => items.daily.set_checked(on),
                Change::Automatic(on) => items.automatic.set_checked(on),
                Change::Update(text) => items.update.set_text(text),
            }
        });
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::*;
    use tauri::{
        Manager, Wry,
        menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu},
        tray::TrayIcon,
    };

    struct Items {
        update: MenuItem<Wry>,
        daily: CheckMenuItem<Wry>,
        automatic: CheckMenuItem<Wry>,
        login: CheckMenuItem<Wry>,
    }

    pub fn attach(icon: &TrayIcon, checked: Checked) -> tauri::Result<()> {
        let app = icon.app_handle();
        let item = |id, text| MenuItem::with_id(app, id, text, true, None::<&str>);
        let check = |id, text, enabled, on| {
            CheckMenuItem::with_id(app, id, text, enabled, on, None::<&str>)
        };
        let line = || PredefinedMenuItem::separator(app);
        let update = item(UPDATE, UPDATE_TEXT)?;
        let daily = check(DAILY, DAILY_TEXT, true, checked.daily)?;
        let automatic = check(
            AUTOMATIC,
            AUTOMATIC_TEXT,
            crate::update::CAN_BE_AUTOMATIC,
            checked.automatic,
        )?;
        let login = check(LOGIN, LOGIN_TEXT, true, checked.login)?;
        let updates = Submenu::with_items(
            app,
            UPDATES_TEXT,
            true,
            &[&update, &line()?, &daily, &automatic],
        )?;
        let menu = Menu::with_items(
            app,
            &[
                &item(OPEN, OPEN_TEXT)?,
                &line()?,
                &updates,
                &login,
                &line()?,
                &item(QUIT, QUIT_TEXT)?,
            ],
        )?;
        icon.set_menu(Some(menu))?;
        app.manage(Items {
            update,
            daily,
            automatic,
            login,
        });
        Ok(())
    }

    pub fn change(app: &AppHandle, change: Change) {
        let Some(items) = app.try_state::<Items>() else {
            return;
        };
        let _ = match change {
            Change::Login(on) => items.login.set_checked(on),
            Change::Daily(on) => items.daily.set_checked(on),
            Change::Automatic(on) => items.automatic.set_checked(on),
            Change::Update(text) => items.update.set_text(text),
        };
    }
}
