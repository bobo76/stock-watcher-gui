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

## Builds and releases

GitHub Actions builds, tests and lints every pull request and every push to `master`, on Ubuntu 24.04 and Windows. Each run
keeps the packaged app as an artifact. Pull requests that only change documentation skip these jobs.

To publish a release, set the version in `Cargo.toml`, run `cargo check` to update `Cargo.lock`, commit, then push a matching tag:

```bash
git tag v0.1.0 && git push origin v0.1.0
```
