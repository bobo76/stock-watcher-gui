# stock-watcher-gui

Desktop view of the stock-watcher service: a sortable, filterable table of every watched stock, and a panel with the
price chart (1 week to 1 year, with the days a rule started triggering), prices, rules and last alerts of the one you click. Read-only; refreshes every 30 seconds.

The window's size and position, and the widths of the details panel and table columns, are saved for the next start in
`~/.local/share/stock-watcher-gui/`. Wayland does not let an app read or choose its position, so there only the rest is restored.

```bash
cargo run --release
cargo install --path .    # then: stock-watcher-gui
```

The service is expected at `http://127.0.0.1:8091`; change it with `--url` or `STOCK_WATCHER_URL` (plain HTTP only).
It shares its API client with `../stock-watcher-cli`, so keep both folders side by side.
