# stock-watcher-gui

Desktop view of the stock-watcher service: a sortable, filterable table of every watched stock, and a panel with the
price chart (1 week to 1 year, with the days a rule started triggering, the trendline and its swing points), prices, rules and last alerts of the one you click. Read-only; refreshes every 30 seconds.

The window's size and position, and the widths of the details panel and table columns, are saved for the next start in
`~/.local/share/stock-watcher-gui/`. Wayland does not let an app read or choose its position, so there only the rest is restored.

## Install on Linux

Unpack `stock-watcher-gui-linux-x64.tar.gz` from the latest GitHub release and run its installer (per user, no sudo):

```bash
tar -xzf stock-watcher-gui-linux-x64.tar.gz
stock-watcher-gui-linux-x64/install.sh
```

It puts the app in `~/.local/opt/stock-watcher-gui` (linked from `~/.local/bin`), plus the desktop entry and icons under
`~/.local/share`. Run a newer tarball's `install.sh` to upgrade in place. `install.sh --uninstall` removes it and keeps the
saved window layout.

## Build and run

```bash
cargo run --release
cargo install --path .    # then: stock-watcher-gui
```

The service is expected at `http://127.0.0.1:8091`; change it with `--url` or `STOCK_WATCHER_URL` (plain HTTP only).

## Service on another machine

The service must accept network connections: see "State API" in its README. Then try it with that machine's address:

```bash
stock-watcher-gui --url http://192.168.1.50:8091
```

To make the desktop launcher use it too, set the variable for your whole session, then log out and back in:

- Linux with systemd: put `STOCK_WATCHER_URL=http://192.168.1.50:8091` in `~/.config/environment.d/stock-watcher.conf`
- Windows: `setx STOCK_WATCHER_URL http://192.168.1.50:8091`

## Builds and releases

GitHub Actions builds, tests and lints every pull request and every push to `master`, on Ubuntu 24.04 and Windows. Each run
keeps the packaged app as an artifact. Pull requests that only change documentation skip these jobs.

To publish a release, set the version in `Cargo.toml`, run `cargo check` to update `Cargo.lock`, commit, then push a matching tag:

```bash
git tag v0.1.0 && git push origin v0.1.0
```
