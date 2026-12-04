# Surge

An HTTP load tester for the terminal (Rust, ratatui) that times each request from its due time, so coordinated omission can't hide a stall. Idea #16 in `rwetz/project-ideas`.

Workspace rules (placement, testing budget, CI, deletion, headers) live in `Dev/AGENTS.md`.
This file holds only what is specific to this project.

## Design family

RAW Titanium (neither Ferrite nor Nexis; a terminal tool like logscope). Palette: `brand/heptagram/palettes/raw-titanium.json`.
Every color goes through `src/theme.rs`. The warn and bad status colors are the only ones outside the palette.

## Run, test, build

| Task | Command |
|---|---|
| Run | `cargo run --release -- http://127.0.0.1:8080/` (and `cargo run --release -- serve --stall-every 10s` in another terminal) |
| Test | `cargo test` |
| Lint | `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` |

A ratatui build is light, not a GPUI build. Run local cargo at below-normal priority (`start /belownormal /wait /b cargo …`); CI does the rest.

Tests follow the workspace **Testing budget**. What's worth testing here: the histogram's bucket math, duration parsing, settings fallback, the stall window, and `tests/coordinated_omission.rs`, the one end-to-end test of the tool's core claim. Its margins are wide on purpose (400 ms stall, 100 ms threshold); don't tighten them.

## Layout

| Path | What lives there |
|---|---|
| `src/engine.rs` | Pacer thread, workers, collector, `Summary` |
| `src/hist.rs` | Log-linear histogram |
| `src/serve.rs` | Stalling test server |
| `src/app.rs`, `src/ui.rs` | TUI state and keys; drawing (pure) |
| `src/capture.rs`, `tools/capture.mjs` | README screenshot pipeline |
| `docs/main.png` | README screenshot; retake when the run screen changes visibly |

## Do not touch

- `docs/capture.html` and `surge-*.json` exports are throwaway output (gitignored).

## Why it is built this way

- **The pacer is an OS thread, not a tokio timer.** Tokio wakes on the OS tick (15.6 ms on Windows), which added ~8 ms of fake p50 latency. `std::thread::sleep` uses high-resolution timers. `timeBeginPeriod(1)` was tried and did not help.
- **Latency is due-time based; service time is kept too.** Showing both is the product. Don't collapse them into one number.
- **Per-connection shards, merged by a collector.** Workers never touch `Live`, so the hot path is one uncontended mutex per sample.
