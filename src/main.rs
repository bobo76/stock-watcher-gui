mod api;
mod app;
mod fetcher;
mod format;
mod history_chart;
mod stock_list;

use clap::Parser;
use eframe::egui;

use app::WatcherApp;
use fetcher::Fetcher;

const APP_NAME: &str = "Stock Watcher";

/// Desktop view of what the stock-watcher service is watching.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// Base URL of the stock-watcher service
    #[arg(
        long,
        env = "STOCK_WATCHER_URL",
        default_value = "http://127.0.0.1:8091"
    )]
    url: String,
}

fn main() -> eframe::Result {
    let args = Args::parse();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("stock-watcher-gui")
            .with_inner_size([1150.0, 720.0])
            .with_min_inner_size([700.0, 400.0]),
        ..Default::default()
    };
    eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| {
            let fetcher = Fetcher::start(&args.url, cc.egui_ctx.clone());
            Ok(Box::new(WatcherApp::new(fetcher)))
        }),
    )
}
