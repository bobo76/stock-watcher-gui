use std::time::Duration;

use anyhow::{Context, Result, bail};
use jiff::{Timestamp, civil::Date};
use serde::Deserialize;

const TIMEOUT: Duration = Duration::from_secs(10);

/// Response of `GET /api/state`; the last poll is absent until the service's startup poll ends.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatcherState {
    pub last_poll_at: Option<Timestamp>,
    pub next_poll_at: Option<Timestamp>,
    pub dry_run: bool,
    pub stock_count: u64,
    pub triggered_rule_count: u64,
    pub fetch_failure_count: u64,
    pub stocks: Vec<StockState>,
}

/// One watched stock; prices are absent when no fetch has succeeded since the service started.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StockState {
    pub symbol: String,
    pub name: Option<String>,
    pub groups: Vec<String>,
    pub fetch_failed: bool,
    pub priced_at: Option<Timestamp>,
    pub trade_date: Option<Date>,
    pub price: Option<f64>,
    pub currency: Option<String>,
    pub previous_close: Option<f64>,
    pub day_change_pct: Option<f64>,
    // Spelled out: camelCase would capitalise the W
    #[serde(rename = "high52w")]
    pub high_52w: Option<f64>,
    #[serde(rename = "low52w")]
    pub low_52w: Option<f64>,
    pub from_high_pct: Option<f64>,
    pub sma_days: Option<u32>,
    pub sma: Option<f64>,
    pub vs_sma_pct: Option<f64>,
    pub rules: Vec<RuleState>,
}

/// Rule names and statuses stay strings, so a rule added to the service needs no change here.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleState {
    pub rule: String,
    pub triggered: bool,
    pub message: Option<String>,
    pub alert_status: String,
    pub last_alert_at: Option<Timestamp>,
    pub last_alert_message: Option<String>,
}

/// Response of `GET /api/stocks/{symbol}/history`; without closes when no fetch has succeeded since the service started.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StockHistory {
    pub currency: Option<String>,
    /// Oldest first; the last one is the latest price
    pub closes: Vec<DailyClose>,
    /// Oldest first; absent from services that predate it
    #[serde(default)]
    pub events: Vec<RuleEvent>,
    /// One per trendline rule of the stock; absent from services that predate it
    #[serde(default)]
    pub trendlines: Vec<Trendline>,
}

/// The swing points of a trendline rule, and the two its line runs through: absent when they give no line.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trendline {
    pub rule: String,
    pub start: Option<DailyClose>,
    pub through: Option<DailyClose>,
    /// Oldest first
    pub swing_points: Vec<DailyClose>,
}

/// A trading day on which a rule started triggering.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleEvent {
    pub date: Date,
    pub rule: String,
    pub group: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyClose {
    pub date: Date,
    pub close: f64,
}

/// Reads a response body returned by [`Client`].
pub fn parse<'a, T: Deserialize<'a>>(body: &'a str) -> Result<T> {
    serde_json::from_str(body).context("unexpected response from stock-watcher")
}

pub struct Client {
    agent: ureq::Agent,
    base_url: String,
}

impl Client {
    pub fn new(base_url: &str) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .build();
        Self {
            agent: config.into(),
            base_url: base_url.trim_end_matches('/').to_owned(),
        }
    }

    pub fn state(&self) -> Result<String> {
        match self.get("/api/state")? {
            (200, body) => Ok(body),
            (404, _) => bail!(
                "{} has no state API; is stock-watcher up to date?",
                self.base_url
            ),
            (status, _) => bail!("stock-watcher answered HTTP {status}"),
        }
    }

    pub fn history(&self, symbol: &str) -> Result<String> {
        match self.get(&format!(
            "/api/stocks/{}/history",
            encode_path_segment(symbol)
        ))? {
            (200, body) => Ok(body),
            (404, _) => bail!("no price history for {symbol}; is stock-watcher up to date?"),
            (status, _) => bail!("stock-watcher answered HTTP {status}"),
        }
    }

    fn get(&self, path: &str) -> Result<(u16, String)> {
        let url = format!("{}{path}", self.base_url);
        let mut response = self.agent.get(&url).call().with_context(|| {
            format!(
                "cannot reach stock-watcher at {}; is the service running?",
                self.base_url
            )
        })?;
        let body = response
            .body_mut()
            .read_to_string()
            .context("cannot read the response from stock-watcher")?;
        Ok((response.status().as_u16(), body))
    }
}

/// Symbols can hold characters that are not valid in a URL, such as the ^ of ^GSPC.
fn encode_path_segment(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread::{self, JoinHandle};

    use super::*;

    /// Answers one request and returns its request line.
    fn serve_once(status: &'static str, body: &'static str) -> (String, JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 1024];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                let count = stream.read(&mut chunk).unwrap();
                assert_ne!(count, 0, "request ended early");
                request.extend_from_slice(&chunk[..count]);
            }
            let length = body.len();
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
            )
            .unwrap();
            let request = String::from_utf8(request).unwrap();
            request.lines().next().unwrap().to_owned()
        });
        (url, server)
    }

    #[test]
    fn history_encodes_symbol_and_reads_daily_closes() {
        let (url, server) = serve_once(
            "200 OK",
            r#"{"symbol":"^GSPC","currency":"USD","closes":[{"date":"2026-10-09","close":20.5}],
                "events":[{"date":"2026-10-09","rule":"RECOVERY","group":"WATCHLIST"}],
                "trendlines":[{"rule":"TRENDLINE_BREAK_UP","start":null,"through":null,
                "swingPoints":[{"date":"2026-10-01","close":22}]}]}"#,
        );

        let body = Client::new(&url).history("^GSPC").unwrap();
        let history: StockHistory = parse(&body).unwrap();

        assert_eq!(history.currency.as_deref(), Some("USD"));
        assert_eq!(
            history.closes,
            [DailyClose {
                date: Date::constant(2026, 10, 9),
                close: 20.5
            }]
        );
        assert_eq!(
            history.events,
            [RuleEvent {
                date: Date::constant(2026, 10, 9),
                rule: "RECOVERY".to_owned(),
                group: "WATCHLIST".to_owned(),
            }]
        );
        assert_eq!(
            history.trendlines,
            [Trendline {
                rule: "TRENDLINE_BREAK_UP".to_owned(),
                start: None,
                through: None,
                swing_points: vec![DailyClose {
                    date: Date::constant(2026, 10, 1),
                    close: 22.0
                }],
            }]
        );
        assert_eq!(
            server.join().unwrap(),
            "GET /api/stocks/%5EGSPC/history HTTP/1.1"
        );
    }

    #[test]
    fn history_reports_unknown_symbol() {
        let (url, server) = serve_once("404 Not Found", "");

        let error = Client::new(&url).history("AAPL").unwrap_err();

        assert_eq!(
            error.to_string(),
            "no price history for AAPL; is stock-watcher up to date?"
        );
        server.join().unwrap();
    }

    #[test]
    fn state_reports_server_error() {
        let (url, server) = serve_once("500 Internal Server Error", "");

        let error = Client::new(&url).state().unwrap_err();

        assert_eq!(error.to_string(), "stock-watcher answered HTTP 500");
        server.join().unwrap();
    }
}
