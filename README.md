<p align="center">
  <img src="assets/logo.svg" width="128" height="128" alt="Surge logo: a white pixel latency spike rising over a flat, dotted steel-blue service-time line">
</p>

<h1 align="center">Surge</h1>

<p align="center">
  An HTTP load tester for the terminal that measures latency honestly:
  each request is timed from when it was due, so a stalling server can't hide.
</p>

<p align="center">
  <a href="https://github.com/rwetz/surge/actions/workflows/ci.yml"><img src="https://github.com/rwetz/surge/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-3D3D42?labelColor=18181B" alt="License: Apache-2.0"></a>
</p>

![Surge after 20 seconds at 2,000 requests per second against a server that freezes for one second every six: p99 latency spikes to about a second three times, while the service-time p99 stays near half a millisecond](docs/main.png)

Surge sends requests on a fixed schedule. Request *i* is due at
`start + i / rate`, and its latency is timed from that moment, not from the
moment it finally went out. When the server freezes, the requests that
should have been sent during the freeze queue up behind it, and their wait
shows up in the numbers.

Most load testers send the next request only after the last reply comes back.
During a freeze they quietly stop sending, so only a handful of requests ever
see it, and the p99 barely moves. That error is called **coordinated
omission**. Surge records both numbers side by side: **latency** (from the
due time) and **service time** (from the send). The gap between them is what
a closed-loop tester leaves out.

The screenshot is a real run against `surge serve` freezing for one second
every six:

| | latency | service time |
|---|---|---|
| p50 | 361 µs | 64 µs |
| p90 | 352 ms | 295 µs |
| p99 | **946 ms** | 555 µs |

## Features

- **Open-loop schedule.** A dedicated pacer thread releases send tickets on
  time using high-resolution OS timers, so surge's own wake-up lag doesn't
  count against the server (tokio's timer alone is 15.6 ms late on Windows).
- **Its own histogram.** A log-linear, HdrHistogram-style histogram,
  accurate to under 0.8% and 30 KB in size. Each connection records into its
  own, and a collector merges them four times a second.
- **Live dashboard.** p99 per second for latency and service time, a
  percentile table with a "hidden" column (how many times worse the true
  latency is), status codes, error kinds and a throughput sparkline.
- **A server to break.** `surge serve` answers `ok`, optionally freezing on a
  schedule (`--stall-every 10s --stall-for 1s`), so the effect is
  reproducible on any machine.
- **Scriptable.** `--headless` prints progress and a summary; `--json` writes
  the full result, including the per-second timeline.
- **Settings and a welcome screen.** Defaults for rate, connections,
  duration and timeout, two themes, saved between runs.

| Keys | |
|---|---|
| <kbd>Enter</kbd> | Start the run (new-run form) |
| <kbd>Tab</kbd> <kbd>↑</kbd> <kbd>↓</kbd> | Move between fields; typing replaces the highlighted value |
| <kbd>←</kbd> <kbd>→</kbd> | Step rate, connections or duration through common values |
| <kbd>Delete</kbd> | Clear the field |
| <kbd>Esc</kbd> | Stop the run; back to the form once it's done |
| <kbd>r</kbd> | Rerun with the same settings |
| <kbd>n</kbd> | New run |
| <kbd>t</kbd> | Show or hide service time |
| <kbd>e</kbd> | Export the run as JSON (`surge-<start time>.json`; pressing again updates it) |
| <kbd>s</kbd> <kbd>F2</kbd> | Settings |
| <kbd>?</kbd> <kbd>F1</kbd> | Welcome and about |
| <kbd>q</kbd> <kbd>Ctrl</kbd>+<kbd>C</kbd> | Quit |

## Install

### Download

No release is published yet. Build from source for now.

### From source

```bash
git clone https://github.com/rwetz/surge
cd surge
cargo install --path .
```

## Usage

```bash
surge                                         # open the new-run form
surge http://127.0.0.1:8080/ -r 2000 -c 64 -d 30s
surge http://localhost:3000/api -m POST -H 'Content-Type: application/json' --body '{"q":1}'
surge http://127.0.0.1:8080/ -d 1m --json result.json   # no TUI
surge serve --port 8080 --stall-every 10s --stall-for 1s
```

| Flag | Default | Effect |
|---|---|---|
| `-r, --rate` | 1000 | Requests per second. `0` sends as fast as possible (closed loop, so latency equals service time). |
| `-c, --connections` | 50 | Open connections, one request in flight on each. |
| `-d, --duration` | 30s | `500ms`, `30s`, `2m`, `1h`. |
| `-m, --method` | GET | HTTP method. |
| `-H, --header` | | Extra header, repeatable. |
| `--body` | | Request body. |
| `--timeout` | 10s | Per-request timeout; a timeout counts as an error and reconnects. |
| `--headless` | | No TUI. Also implied by `--json` or when stdout isn't a terminal. |
| `--json PATH` | | Write the summary and timeline as JSON. |
| `--settings` | | Open the settings screen first. |

Defaults come from the settings file; flags override them for one run and are
never saved.

**Limits.** HTTP/1.1 over plain `http://` only: no TLS or HTTP/2 yet. Each
connection carries one request at a time (no pipelining). If every
connection is busy, new requests wait for one to free up, and that wait
counts as latency, which is correct for an open-loop test. If you see latency
climb while the server's own metrics stay flat, raise `-c`.

## Configuration

Settings are TOML, written by the settings screen:

| OS | Path |
|---|---|
| Windows | `%APPDATA%\surge\config.toml` |
| macOS | `~/Library/Application Support/surge/config.toml` |
| Linux | `$XDG_CONFIG_HOME/surge/config.toml` (or `~/.config/…`) |

`SURGE_CONFIG` points it somewhere else.

```toml
theme = "titanium"     # titanium | terminal
rate = 1000            # 0 = as fast as possible
connections = 50
duration_secs = 30
timeout_ms = 10000
show_service = true
refresh_hz = 20
```

## Development

```bash
cargo test           # histogram, durations, settings, stall timing, and the coordinated-omission test
cargo clippy --all-targets -- -D warnings
```

| Path | What lives there |
|---|---|
| `src/hist.rs` | The latency histogram. |
| `src/engine.rs` | Pacer thread, connection workers, collector, summary. |
| `src/serve.rs` | `surge serve`, the stalling test server. |
| `src/app.rs`, `src/ui.rs` | TUI state and key handling; drawing. |
| `src/settings.rs`, `src/theme.rs` | Settings file; colors (RAW Titanium palette). |
| `src/capture.rs`, `tools/capture.mjs` | README screenshot: renders a real run's screen to HTML, then PNG. |

To retake the screenshot:

```bash
surge serve --port 18080 --stall-every 6s --stall-for 1s &
surge http://127.0.0.1:18080/ -r 2000 -c 64 -d 20s --capture docs/capture.html
node tools/capture.mjs   # needs Playwright and Edge (or SURGE_BROWSER=chrome)
```

## License

Apache-2.0, see [LICENSE](LICENSE).

---

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/heptagram-white.svg">
    <img src="docs/brand/heptagram-black.svg" alt="heptagram" width="48">
  </picture>
</p>
