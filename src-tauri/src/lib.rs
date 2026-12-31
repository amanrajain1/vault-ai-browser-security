mod ai;
mod cloud;
mod credentials;
mod embed;
mod firewall;
mod research;
mod storage;
mod tabs;

use std::sync::Mutex;

use firewall::gate::GateManager;
use storage::Db;
use tabs::{TabManager, CHROME_LABEL};
use tauri::webview::WebviewBuilder;
use tauri::{LogicalPosition, LogicalSize, Manager, WebviewUrl, WindowEvent};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(TabManager::default())
        .manage(GateManager::default())
        .invoke_handler(tauri::generate_handler![
            tabs::create_tab,
            tabs::close_tab,
            tabs::activate_tab,
            tabs::navigate,
            tabs::go_back,
            tabs::go_forward,
            tabs::reload_tab,
            tabs::set_chrome_height,
            tabs::set_chrome_expanded,
            tabs::set_sidebar_width,
            tabs::reorder_tabs,
            tabs::list_tabs,
            tabs::request_page_extract,
            tabs::report_page_meta,
            tabs::report_page_text,
            tabs::report_shortcut,
            tabs::report_selection,
            tabs::report_open_url,
            tabs::clear_browsing_data,
            tabs::create_group,
            tabs::set_tab_group,
            tabs::update_group,
            tabs::remove_group,
            research::research_run,
            credentials::add_credential,
            credentials::list_credentials,
            credentials::delete_credential,
            credentials::copy_credential,
            storage::search_history,
            storage::search_history_semantic,
            storage::list_history,
            storage::delete_history_entry,
            storage::clear_history,
            storage::add_bookmark,
            storage::remove_bookmark,
            storage::list_bookmarks,
            storage::is_bookmarked,
            storage::get_settings,
            storage::set_setting,
            storage::save_workspace,
            storage::list_workspaces,
            storage::restore_workspace,
            storage::delete_workspace,
            storage::get_site_policy,
            storage::set_site_policy,
            ai::ai_models,
            ai::ai_chat,
            ai::set_api_key,
            ai::has_api_key,
            firewall::gate::gate_approve,
            firewall::gate::gate_deny,
            firewall::audit::audit_list,
            firewall::audit::audit_export_json,
            firewall::audit::audit_verify
        ])
        .on_window_event(|window, event| {
            if matches!(event, WindowEvent::Resized(_)) {
                tabs::relayout(window.app_handle());
            }
        })
        .setup(|app| {
            // Storage (Zone 1): history + settings in the app data dir.
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let conn = storage::open(&data_dir.join("vault.db"))
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
            app.manage(Db(Mutex::new(conn)));

            // Non-overlapping multiwebview layout: the "chrome" webview is a
            // top strip (React tab strip + address bar); tab webviews fill
            // the area below it. See tabs::layout_all.
            let window = tauri::window::WindowBuilder::new(app, "main")
                .title("Vault")
                .inner_size(1280.0, 800.0)
                .min_inner_size(800.0, 500.0)
                .build()?;

            let scale = window.scale_factor()?;
            let size = window.inner_size()?.to_logical::<f64>(scale);
            // Starts full-window (there are no tabs yet); shrinks to the bar
            // strip as soon as the UI reports its height via set_chrome_height.
            let chrome = WebviewBuilder::new(CHROME_LABEL, WebviewUrl::App("index.html".into()));
            window.add_child(
                chrome,
                LogicalPosition::new(0.0, 0.0),
                LogicalSize::new(size.width, size.height),
            )?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
