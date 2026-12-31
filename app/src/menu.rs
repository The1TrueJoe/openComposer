//! The macOS menu bar. The UI owns the menus (`ui/src/lib/keymap.ts`): it sends them here with
//! each item's words, key and whether it can run now, and every click comes back to it as a
//! `menu` event with the item's id, so the bar runs the same commands as the palette and the
//! keys. The system's own items (Services, Hide, Quit, and Cut, Copy, Paste and Select All,
//! which must reach whichever field has the focus) are the system's. Windows and Linux get the
//! same menus drawn in the window, so this sets nothing there.

use serde::Deserialize;
use tauri::menu::{
    CheckMenuItemBuilder, Menu, MenuBuilder, MenuItemBuilder, Submenu, SubmenuBuilder,
};
use tauri::{AppHandle, Emitter, Runtime};

#[derive(Debug, Deserialize)]
pub struct MenuSpec {
    pub title: String,
    pub items: Vec<ItemSpec>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ItemSpec {
    Command {
        id: String,
        label: String,
        /// "CmdOrCtrl+Shift+Z".
        #[serde(default)]
        accel: Option<String>,
        enabled: bool,
        #[serde(default)]
        checked: Option<bool>,
    },
    Native {
        role: String,
    },
    Separator,
}

fn submenu<R: Runtime>(app: &AppHandle<R>, m: &MenuSpec) -> tauri::Result<Submenu<R>> {
    let mut b = SubmenuBuilder::new(app, &m.title);
    for it in &m.items {
        b = match it {
            ItemSpec::Separator => b.separator(),
            ItemSpec::Command {
                id,
                label,
                accel,
                enabled,
                checked: Some(on),
            } => {
                let mut i = CheckMenuItemBuilder::with_id(id.as_str(), label)
                    .checked(*on)
                    .enabled(*enabled);
                if let Some(a) = accel {
                    i = i.accelerator(a);
                }
                b.item(&i.build(app)?)
            }
            ItemSpec::Command {
                id,
                label,
                accel,
                enabled,
                checked: None,
            } => {
                let mut i = MenuItemBuilder::with_id(id.as_str(), label).enabled(*enabled);
                if let Some(a) = accel {
                    i = i.accelerator(a);
                }
                b.item(&i.build(app)?)
            }
            ItemSpec::Native { role } => match role.as_str() {
                "about" => b.about(None),
                "services" => b.services(),
                "hide" => b.hide(),
                "hide_others" => b.hide_others(),
                "show_all" => b.show_all(),
                "quit" => b.quit(),
                "cut" => b.cut(),
                "copy" => b.copy(),
                "paste" => b.paste(),
                "select_all" => b.select_all(),
                "minimize" => b.minimize(),
                "zoom" => b.maximize(),
                "fullscreen" => b.fullscreen(),
                "close_window" => b.close_window(),
                // A role this build doesn't know: left out rather than failing the whole bar.
                _ => b,
            },
        };
    }
    b.build()
}

fn build<R: Runtime>(app: &AppHandle<R>, menus: &[MenuSpec]) -> tauri::Result<Menu<R>> {
    let mut b = MenuBuilder::new(app);
    for m in menus {
        b = b.item(&submenu(app, m)?);
    }
    b.build()
}

/// Replace the menu bar with these menus. Sent again whenever what can run changes; the bar is
/// small, so it is rebuilt rather than patched item by item.
#[tauri::command]
pub fn set_app_menu(app: AppHandle, menus: Vec<MenuSpec>) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Ok(());
    }
    let menu = build(&app, &menus).map_err(|e| e.to_string())?;
    app.set_menu(menu).map_err(|e| e.to_string())?;
    Ok(())
}

/// A click on one of the UI's items: its id goes back to the UI.
pub fn on_event<R: Runtime>(app: &AppHandle<R>, id: &str) {
    let _ = app.emit("menu", id);
}
