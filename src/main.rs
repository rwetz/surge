// ╔══════════════════════════════════════╗
// ║  Ryan Wetzstein                      ║
// ║  Surge                               ║
// ║  2026                                ║
// ╚══════════════════════════════════════╝

use std::io::IsTerminal;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use bytes::Bytes;
use clap::{Parser, Subcommand};
use hyper::Method;

use surge::app::{self, App};
use surge::engine::{self, Plan, Summary, parse_duration};
use surge::serve::{self, ServeConfig};
use surge::settings::Settings;
use surge::ui::{fmt_count, fmt_us};

/// An HTTP load tester that measures latency honestly.
///
/// Requests go out on a fixed schedule and latency is timed from when each
/// one was due, so a stalling server can't hide behind coordinated omission.
/// With no URL, opens the new-run form.
#[derive(Parser)]
#[command(name = "surge", version, args_conflicts_with_subcommands = true)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,

    /// Target URL (http:// only for now).
    url: Option<String>,

    /// Requests per second; 0 sends as fast as possible (closed loop).
    #[arg(short, long)]
    rate: Option<u64>,

    /// Open connections, one request in flight on each.
    #[arg(short, long)]
    connections: Option<usize>,

    /// How long to run: 500ms, 30s, 2m.
    #[arg(short, long, value_parser = parse_duration)]
    duration: Option<Duration>,

    /// HTTP method.
    #[arg(short, long, default_value = "GET")]
    method: String,

    /// Extra header, repeatable: -H 'Authorization: Bearer x'.
    #[arg(short = 'H', long = "header")]
    headers: Vec<String>,

    /// Request body.
    #[arg(long)]
    body: Option<String>,

    /// Per-request timeout: 2s, 500ms.
    #[arg(long, value_parser = parse_duration)]
    timeout: Option<Duration>,

    /// No TUI: print progress to stderr and a summary to stdout.
    #[arg(long)]
    headless: bool,

    /// Write the run's summary as JSON (implies --headless).
    #[arg(long)]
    json: Option<PathBuf>,

    /// Open the settings screen first.
    #[arg(long)]
    settings: bool,

    /// Render the finished run's screen to HTML (README capture; implies --headless).
    #[arg(long, hide = true)]
    capture: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run a small test server, optionally with periodic stalls.
    Serve {
        #[arg(short, long, default_value_t = 8080)]
        port: u16,
        /// Stall once per period, e.g. 10s.
        #[arg(long, value_parser = parse_duration)]
        stall_every: Option<Duration>,
        /// How long each stall lasts.
        #[arg(long, value_parser = parse_duration, default_value = "1s")]
        stall_for: Duration,
        /// Fixed delay added to every response.
        #[arg(long, value_parser = parse_duration, default_value = "0s")]
        delay: Duration,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let rt = tokio::runtime::Runtime::new()?;

    if let Some(Cmd::Serve {
        port,
        stall_every,
        stall_for,
        delay,
    }) = cli.cmd
    {
        let cfg = ServeConfig {
            delay,
            stall_every,
            stall_for,
        };
        return rt.block_on(async move {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
                .await
                .with_context(|| format!("could not bind 127.0.0.1:{port}"))?;
            match stall_every {
                Some(every) => eprintln!(
                    "surge serve: http://127.0.0.1:{port}/  stalls {} every {}",
                    fmt_us(stall_for.as_micros() as u64),
                    fmt_us(every.as_micros() as u64)
                ),
                None => eprintln!("surge serve: http://127.0.0.1:{port}/"),
            }
            serve::serve(listener, cfg).await?;
            Ok(())
        });
    }

    let (settings, warning) = Settings::load();
    if let Some(w) = &warning {
        eprintln!("surge: {w}");
    }

    let mut plan = Plan::new(cli.url.as_deref().unwrap_or(""));
    plan.rate = cli.rate.unwrap_or(settings.rate);
    plan.connections = cli.connections.unwrap_or(settings.connections);
    plan.duration = cli
        .duration
        .unwrap_or(Duration::from_secs(settings.duration_secs));
    plan.timeout = cli
        .timeout
        .unwrap_or(Duration::from_millis(settings.timeout_ms));
    plan.method =
        Method::from_bytes(cli.method.to_uppercase().as_bytes()).context("bad --method")?;
    plan.body = cli.body.map(Bytes::from).unwrap_or_default();
    for h in &cli.headers {
        plan.add_header(h)?;
    }

    let headless = cli.headless
        || cli.json.is_some()
        || cli.capture.is_some()
        || !std::io::stdout().is_terminal();
    if headless {
        anyhow::ensure!(cli.url.is_some(), "a URL is required without the TUI");
        return run_headless(&rt, plan, settings, cli.json, cli.capture);
    }

    let start_now = cli.url.is_some();
    let mut app = App::new(rt.handle().clone(), settings.clone(), plan, start_now);
    if let Some(w) = warning {
        app.note = Some(w);
    }
    if cli.settings {
        app.on_key(ratatui::crossterm::event::KeyEvent::from(
            ratatui::crossterm::event::KeyCode::F(2),
        ));
    }
    app::run_tui(&mut app)?;
    if let Some(run) = &app.run {
        print_summary(&Summary::new(&run.plan, &run.live.lock().unwrap()));
    }
    rt.shutdown_timeout(Duration::from_millis(200));
    Ok(())
}

fn run_headless(
    rt: &tokio::runtime::Runtime,
    plan: Plan,
    settings: Settings,
    json: Option<PathBuf>,
    capture: Option<PathBuf>,
) -> Result<()> {
    let run = engine::start(rt.handle(), plan)?;
    let mut last = 0;
    while !run.is_finished() {
        std::thread::sleep(Duration::from_millis(100));
        let live = run.live.lock().unwrap();
        if let Some(p) = live.timeline.last().filter(|p| p.second + 1 > last) {
            last = p.second + 1;
            eprintln!(
                "{:>5}s  {:>8} req  p50 {:>9}  p99 {:>9}  errors {}",
                last,
                fmt_count(p.requests),
                fmt_us(p.p50_us),
                fmt_us(p.p99_us),
                p.errors
            );
        }
    }
    let summary = Summary::new(&run.plan, &run.live.lock().unwrap());
    print_summary(&summary);
    if let Some(path) = json {
        std::fs::write(&path, serde_json::to_string_pretty(&summary)?)
            .with_context(|| format!("could not write {}", path.display()))?;
        eprintln!("wrote {}", path.display());
    }
    if let Some(path) = capture {
        let app = App::with_run(rt.handle().clone(), settings, run);
        std::fs::write(&path, surge::capture::to_html(&app, 132, 38)?)?;
        eprintln!("wrote {}", path.display());
    }
    Ok(())
}

fn print_summary(s: &Summary) {
    println!();
    println!(
        "{} {}  {} requests in {:.1}s, {:.0}/s achieved{}",
        s.method,
        s.url,
        s.requests,
        s.seconds,
        s.achieved_rate,
        if s.target_rate > 0 {
            format!(" of {}/s", s.target_rate)
        } else {
            String::new()
        }
    );
    println!("            latency    service");
    let (l, v) = (&s.latency_us, &s.service_us);
    for (name, a, b) in [
        ("p50", l.p50, v.p50),
        ("p90", l.p90, v.p90),
        ("p99", l.p99, v.p99),
        ("p99.9", l.p999, v.p999),
        ("max", l.max, v.max),
    ] {
        println!("  {name:<7} {:>10} {:>10}", fmt_us(a), fmt_us(b));
    }
    let codes: Vec<String> = s.status.iter().map(|(c, n)| format!("{c}: {n}")).collect();
    println!(
        "  status  {}",
        if codes.is_empty() {
            "none".into()
        } else {
            codes.join(", ")
        }
    );
    if s.errors > 0 {
        let kinds: Vec<String> = s
            .error_kinds
            .iter()
            .map(|(k, n)| format!("{k}: {n}"))
            .collect();
        println!("  errors  {}", kinds.join(", "));
    }
}
