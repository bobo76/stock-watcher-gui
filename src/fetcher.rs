use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use anyhow::Result;
use eframe::egui;
use stock_watcher_cli::api::{Client, StockHistory, WatcherState, parse};

/// The service polls every 15 minutes; this only bounds how late a new poll shows up.
const REFRESH_INTERVAL: Duration = Duration::from_secs(30);

/// The closes of one stock, by symbol.
pub type HistoryResult = (String, Result<StockHistory>);

/// Fetches on its own threads, so a slow or stopped service never freezes the window.
pub struct Fetcher {
    refresh: Sender<()>,
    results: Receiver<Result<WatcherState>>,
    history_requests: Sender<String>,
    histories: Receiver<HistoryResult>,
}

impl Fetcher {
    pub fn start(url: &str, ctx: egui::Context) -> Self {
        let (history_requests, histories) = start_history_thread(Client::new(url), ctx.clone());
        let client = Client::new(url);
        let (refresh, refresh_requests) = mpsc::channel();
        let (result_sender, results) = mpsc::channel();
        thread::spawn(move || {
            loop {
                let result = client.state().and_then(|body| parse(&body));
                if result_sender.send(result).is_err() {
                    return;
                }
                ctx.request_repaint();
                if let Err(RecvTimeoutError::Disconnected) =
                    refresh_requests.recv_timeout(REFRESH_INTERVAL)
                {
                    return;
                }
            }
        });
        Self {
            refresh,
            results,
            history_requests,
            histories,
        }
    }

    pub fn refresh(&self) {
        // Fails only if the thread is gone, which leaves nothing to refresh
        let _ = self.refresh.send(());
    }

    pub fn latest(&self) -> Option<Result<WatcherState>> {
        self.results.try_iter().last()
    }

    pub fn request_history(&self, symbol: String) {
        // Same as in refresh
        let _ = self.history_requests.send(symbol);
    }

    pub fn latest_history(&self) -> Option<HistoryResult> {
        self.histories.try_iter().last()
    }
}

fn start_history_thread(
    client: Client,
    ctx: egui::Context,
) -> (Sender<String>, Receiver<HistoryResult>) {
    let (request_sender, requests) = mpsc::channel::<String>();
    let (result_sender, results) = mpsc::channel();
    thread::spawn(move || {
        while let Ok(requested) = requests.recv() {
            // Only the stock clicked last is still on screen
            let symbol = requests.try_iter().last().unwrap_or(requested);
            let history = client.history(&symbol).and_then(|body| parse(&body));
            if result_sender.send((symbol, history)).is_err() {
                return;
            }
            ctx.request_repaint();
        }
    });
    (request_sender, results)
}
