use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use anyhow::Result;
use eframe::egui;
use stock_watcher_cli::api::{Client, WatcherState, parse};

/// The service polls every 15 minutes; this only bounds how late a new poll shows up.
const REFRESH_INTERVAL: Duration = Duration::from_secs(30);

/// Fetches the state on its own thread, so a slow or stopped service never freezes the window.
pub struct Fetcher {
    refresh: Sender<()>,
    results: Receiver<Result<WatcherState>>,
}

impl Fetcher {
    pub fn start(url: &str, ctx: egui::Context) -> Self {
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
        Self { refresh, results }
    }

    pub fn refresh(&self) {
        // Fails only if the thread is gone, which leaves nothing to refresh
        let _ = self.refresh.send(());
    }

    pub fn latest(&self) -> Option<Result<WatcherState>> {
        self.results.try_iter().last()
    }
}
