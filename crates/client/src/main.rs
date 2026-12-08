#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod account;
mod assets;
mod database;
mod logging;
mod pages;
mod scan_fill;
mod screens;
mod state;

use crate::state::{Io, Runner, Theme};
use assets::AppAssets;
use gpui_kit::{AppContext, base::Root};
use scan_fill::ScanFill;

const INSTANCE_LOCK: &str = "Local\\AeonLogics.ScanFill";
const WINDOW_TITLE: &str = "Scan&Fill";

fn main() {
    let files = state::launch_files();
    if !files.is_empty() {
        state::hand_over(&files);
    }
    let Some(_instance) = win_ops::SingleInstance::acquire(INSTANCE_LOCK) else {
        win_ops::focus_window(WINDOW_TITLE);
        return;
    };
    let _log_guard = logging::init();
    logging::install_panic_hook();
    tracing::info!("starting Scan&Fill {}", env!("CARGO_PKG_VERSION"));

    gpui_kit::application().with_assets(AppAssets).run(|cx| {
        gpui_kit::init(cx);
        Theme::provide(cx);
        Io::provide(cx);
        Runner::provide(cx);

        let win_ops = ScanFill::window_options(cx);
        gpui_kit::open_window(win_ops, cx, |window, cx| {
            let _ = Theme::follow_system(window);
            let app = ScanFill::build_view(window, cx);
            cx.new(|cx| Root::new(app, window, cx))
        })
        .expect("failed to open window");
        cx.on_window_closed(|cx, _| cx.quit()).detach();
    })
}
