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
                // One fetch answers all the clicks made during the previous one
                while refresh_requests.try_recv().is_ok() {}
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

    /// Everything fetched since the last call, oldest first.
    pub fn results(&self) -> impl Iterator<Item = Result<WatcherState>> {
        self.results.try_iter()
    }

    pub fn request_history(&self, symbol: String) {
        // Same as in refresh
        let _ = self.history_requests.send(symbol);
    }

    /// Every history fetched since the last call, oldest first.
    pub fn histories(&self) -> impl Iterator<Item = HistoryResult> {
        self.histories.try_iter()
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

#[cfg(test)]
pub mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    const PATIENCE: Duration = Duration::from_secs(5);
    /// Long enough for an unwanted request to a local server to show up
    const QUIET: Duration = Duration::from_millis(200);

    /// A fetcher without threads, and the senders that feed it.
    pub fn fed_by_hand() -> (Fetcher, Sender<Result<WatcherState>>, Sender<HistoryResult>) {
        let (result_sender, results) = mpsc::channel();
        let (history_sender, histories) = mpsc::channel();
        let fetcher = Fetcher {
            refresh: mpsc::channel().0,
            results,
            history_requests: mpsc::channel().0,
            histories,
        };
        (fetcher, result_sender, history_sender)
    }

    /// Reports the path of each request, then answers it once told to.
    fn serve() -> (String, Receiver<String>, Sender<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (path_sender, paths) = mpsc::channel();
        let (answer, answers) = mpsc::channel();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut request = Vec::new();
                let mut chunk = [0; 1024];
                while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                    let count = stream.read(&mut chunk).unwrap();
                    assert_ne!(count, 0, "request ended early");
                    request.extend_from_slice(&chunk[..count]);
                }
                let request = String::from_utf8(request).unwrap();
                let path = request.split(' ').nth(1).unwrap().to_owned();
                if path_sender.send(path).is_err() || answers.recv().is_err() {
                    return;
                }
                stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
                    )
                    .unwrap();
            }
        });
        (url, paths, answer)
    }

    /// The address of a service that is not running.
    fn stopped_service() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    }

    #[test]
    fn refreshes_asked_during_a_fetch_cause_a_single_one() {
        let (url, paths, answer) = serve();
        let fetcher = Fetcher::start(&url, egui::Context::default());
        assert_eq!(paths.recv_timeout(PATIENCE).unwrap(), "/api/state");

        for _ in 0..3 {
            fetcher.refresh();
        }
        answer.send(()).unwrap();
        assert_eq!(paths.recv_timeout(PATIENCE).unwrap(), "/api/state");
        answer.send(()).unwrap();

        assert_eq!(
            paths.recv_timeout(QUIET),
            Err(RecvTimeoutError::Timeout),
            "no third fetch"
        );
    }

    #[test]
    fn only_the_last_history_asked_during_a_fetch_is_fetched() {
        let (url, paths, answer) = serve();
        let (requests, histories) =
            start_history_thread(Client::new(&url), egui::Context::default());
        requests.send("A".to_owned()).unwrap();
        assert_eq!(
            paths.recv_timeout(PATIENCE).unwrap(),
            "/api/stocks/A/history"
        );

        requests.send("B".to_owned()).unwrap();
        requests.send("C".to_owned()).unwrap();
        answer.send(()).unwrap();
        answer.send(()).unwrap();

        assert_eq!(histories.recv_timeout(PATIENCE).unwrap().0, "A");
        assert_eq!(histories.recv_timeout(PATIENCE).unwrap().0, "C");
    }

    #[test]
    fn stopped_service_is_reported_and_threads_end_with_the_fetcher() {
        let Fetcher {
            refresh,
            results,
            history_requests,
            histories,
        } = Fetcher::start(&stopped_service(), egui::Context::default());

        let error = results.recv_timeout(PATIENCE).unwrap().unwrap_err();
        assert!(error.to_string().contains("cannot reach stock-watcher"));

        drop(refresh);
        drop(history_requests);
        assert!(matches!(
            results.recv_timeout(PATIENCE),
            Err(RecvTimeoutError::Disconnected)
        ));
        assert!(matches!(
            histories.recv_timeout(PATIENCE),
            Err(RecvTimeoutError::Disconnected)
        ));
    }
}
