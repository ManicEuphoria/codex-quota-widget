#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod placement;
mod usage;

use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf, sync::Mutex};
use tauri::{
    menu::{CheckMenuItemBuilder, MenuBuilder},
    AppHandle, Emitter, Manager, PhysicalPosition, WebviewWindow,
};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_notification::NotificationExt;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Settings {
    pinned: bool,
    always_on_top: bool,
    autostart: bool,
    notify: bool,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Saved {
    #[serde(flatten)]
    settings: Settings,
    #[serde(flatten)]
    position: PhysicalPosition<i32>,
}

struct Store {
    path: PathBuf,
    saved: Mutex<Saved>,
}

impl Store {
    fn settings(&self) -> Settings {
        self.saved.lock().unwrap().settings
    }

    fn update(&self, change: impl FnOnce(&mut Saved)) -> std::io::Result<()> {
        let mut saved = self.saved.lock().unwrap();
        let before = *saved;
        change(&mut saved);
        if *saved != before {
            fs::create_dir_all(self.path.parent().unwrap())?;
            fs::write(&self.path, serde_json::to_vec(&*saved)?)?;
        }
        Ok(())
    }
}

#[tauri::command]
fn get_settings(app: AppHandle) -> Settings {
    let mut settings = app.state::<Store>().settings();
    settings.autostart = app.autolaunch().is_enabled().unwrap_or(false);
    settings
}

#[tauri::command]
fn show_menu(window: WebviewWindow) -> tauri::Result<()> {
    let settings = get_settings(window.app_handle().clone());
    let check = |id: &str, label: &str, checked| {
        CheckMenuItemBuilder::with_id(id, label)
            .checked(checked)
            .build(&window)
    };
    let menu = MenuBuilder::new(&window)
        .text("refresh", "立即刷新")
        .item(&check("pin", "固定展开", settings.pinned)?)
        .separator()
        .item(&check("top", "始终置顶", settings.always_on_top)?)
        .item(&check("autostart", "开机启动", settings.autostart)?)
        .item(&check("notify", "额度提醒", settings.notify)?)
        .separator()
        .text("quit", "退出")
        .build()?;
    window.popup_menu(&menu)
}

fn menu_action(app: &AppHandle, id: &str) -> Result<(), Box<dyn std::error::Error>> {
    let store = app.state::<Store>();
    match id {
        "refresh" => app.emit("widget://refresh", ())?,
        "pin" => {
            let pinned = !store.settings().pinned;
            store.update(|saved| saved.settings.pinned = pinned)?;
            app.emit("widget://pin", serde_json::json!({ "pinned": pinned }))?;
        }
        "top" => {
            let top = !store.settings().always_on_top;
            app.get_webview_window("main")
                .unwrap()
                .set_always_on_top(top)?;
            store.update(|saved| saved.settings.always_on_top = top)?;
        }
        "autostart" => {
            let launcher = app.autolaunch();
            if launcher.is_enabled()? {
                launcher.disable()?;
            } else {
                launcher.enable()?;
            }
            let enabled = launcher.is_enabled()?;
            store.update(|saved| saved.settings.autostart = enabled)?;
        }
        "notify" => store.update(|saved| saved.settings.notify = !saved.settings.notify)?,
        "quit" => app.exit(0),
        _ => {}
    }
    Ok(())
}

#[tauri::command]
fn notify(app: AppHandle, title: String, body: String) -> Result<(), String> {
    if !app.state::<Store>().settings().notify {
        return Ok(());
    }
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(|e| e.to_string())
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "macos")]
    app.set_activation_policy(tauri::ActivationPolicy::Accessory);

    let window = app.get_webview_window("main").unwrap();
    let path = app.path().app_config_dir()?.join("settings.json");
    let saved = fs::read(&path)
        .ok()
        .and_then(|data| serde_json::from_slice::<Saved>(&data).ok());
    let mut settings = saved.map(|s| s.settings).unwrap_or(Settings {
        pinned: false,
        always_on_top: true,
        autostart: false,
        notify: true,
    });
    // 首次运行（还没有设置文件）默认开机启动；之后以用户在菜单里的选择为准
    if saved.is_none() {
        let _ = app.autolaunch().enable();
    }
    settings.autostart = app.autolaunch().is_enabled().unwrap_or(false);
    let position = placement::restore(&window, saved.map(|s| s.position))?;
    window.set_always_on_top(settings.always_on_top)?;
    app.manage(Store {
        path,
        saved: Mutex::new(Saved { settings, position }),
    });
    #[cfg(target_os = "macos")]
    placement::watch_hover(window);
    Ok(())
}

fn main() {
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder
        .activate_ignoring_other_apps(false)
        .enable_macos_default_menu(false);

    builder
        .plugin(tauri_plugin_single_instance::init(|_, _, _| {}))
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .setup(setup)
        .on_menu_event(|app, event| {
            if let Err(error) = menu_action(app, event.id().as_ref()) {
                eprintln!("菜单操作失败：{error}");
            }
        })
        .invoke_handler(tauri::generate_handler![
            usage::fetch_usage,
            placement::resize,
            placement::drag,
            get_settings,
            show_menu,
            notify
        ])
        .run(tauri::generate_context!())
        .expect("无法启动号池额度浮窗");
}
