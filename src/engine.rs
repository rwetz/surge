// ╔══════════════════════════════════════╗
// ║  Ryan Wetzstein                      ║
// ║  Surge                               ║
// ║  2026                                ║
// ╚══════════════════════════════════════╝

//! The load engine: an open-loop request schedule over a fixed set of
//! HTTP/1.1 connections.
//!
//! With a target rate, request `i` is *due* at `start + i / rate`, whether or
//! not the server has kept up. Its latency is measured from that due time, so
//! when the server stalls, the requests that should have gone out during the
//! stall carry the wait. A closed-loop tester (one that only sends after the
//! previous reply) quietly stops sending during a stall and reports a p99 that
//! hides it: coordinated omission. Surge records both numbers: `latency` (from
//! the due time) and `service` (from the moment the request hit the socket).

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::client::conn::http1::SendRequest;
use hyper::header::{HeaderName, HeaderValue};
use hyper::{Method, Request, Uri};
use hyper_util::rt::TokioIo;
use serde::Serialize;
use tokio::net::TcpStream;
use tokio::runtime::Handle;
use tokio::sync::{Semaphore, watch};
use tokio::task::JoinSet;
use tokio::time::Instant;

use crate::hist::Histogram;

/// Parses `250ms`, `30s`, `2m`, `1h`, or a bare number of seconds.
pub fn parse_duration(s: &str) -> Result<Duration, String> {
    let s = s.trim();
    let split = s
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let n: f64 = num.parse().map_err(|_| format!("not a duration: {s:?}"))?;
    let secs = match unit.trim() {
        "" | "s" => n,
        "ms" => n / 1_000.0,
        "m" => n * 60.0,
        "h" => n * 3_600.0,
        u => return Err(format!("unknown unit {u:?} in {s:?} (use ms, s, m or h)")),
    };
    if !secs.is_finite() || secs < 0.0 {
        return Err(format!("not a duration: {s:?}"));
    }
    Ok(Duration::from_secs_f64(secs))
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub url: String,
    /// Requests per second; 0 sends as fast as the connections allow
    /// (closed loop, so `latency` equals `service`).
    pub rate: u64,
    pub connections: usize,
    pub duration: Duration,
    pub method: Method,
    pub headers: Vec<(HeaderName, HeaderValue)>,
    pub body: Bytes,
    pub timeout: Duration,
}

impl Plan {
    pub fn new(url: &str) -> Self {
        Self {
            url: url.to_string(),
            rate: 1_000,
            connections: 50,
            duration: Duration::from_secs(30),
            method: Method::GET,
            headers: Vec::new(),
            body: Bytes::new(),
            timeout: Duration::from_secs(10),
        }
    }

    pub fn add_header(&mut self, line: &str) -> Result<()> {
        let (k, v) = line
            .split_once(':')
            .ok_or_else(|| anyhow!("header must look like 'Name: value', got {line:?}"))?;
        self.headers.push((
            HeaderName::from_bytes(k.trim().as_bytes())?,
            HeaderValue::from_str(v.trim())?,
        ));
        Ok(())
    }

    fn validate(&self) -> Result<(Uri, String)> {
        if self.connections == 0 {
            bail!("connections must be at least 1");
        }
        if self.duration.is_zero() {
            bail!("duration must be above zero");
        }
        let uri: Uri = self
            .url
            .parse()
            .with_context(|| format!("bad URL {:?}", self.url))?;
        match uri.scheme_str() {
            Some("http") => {}
            Some("https") => bail!("https is not supported yet; point surge at http://"),
            _ => bail!("URL must start with http://"),
        }
        let host = uri.host().ok_or_else(|| anyhow!("URL has no host"))?;
        let authority = format!("{host}:{}", uri.port_u16().unwrap_or(80));
        Ok((uri, authority))
    }
}

/// One second of the run, closed when the collector crosses into the next.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Point {
    pub second: u64,
    pub requests: u64,
    pub errors: u64,
    pub p50_us: u64,
    pub p99_us: u64,
    pub max_us: u64,
    pub service_p99_us: u64,
}

/// Everything the UI and the summary read. Updated by the collector a few
/// times a second; workers never touch it.
#[derive(Debug, Default)]
pub struct Live {
    pub elapsed: Duration,
    pub finished: bool,
    pub latency: Histogram,
    pub service: Histogram,
    pub ok: u64,
    pub errors: u64,
    pub bytes: u64,
    pub status: BTreeMap<u16, u64>,
    pub error_kinds: BTreeMap<&'static str, u64>,
    pub timeline: Vec<Point>,
    pub fatal: Option<String>,
    second: u64,
    sec_latency: Histogram,
    sec_service: Histogram,
    sec_errors: u64,
}

impl Live {
    pub fn requests(&self) -> u64 {
        self.ok + self.errors
    }

    /// Requests per second over the scheduled window. The tail where
    /// in-flight requests drain after the last send doesn't dilute it.
    pub fn achieved_rate(&self, planned: Duration) -> f64 {
        let secs = self.elapsed.min(planned).as_secs_f64();
        if secs > 0.0 {
            self.requests() as f64 / secs
        } else {
            0.0
        }
    }

    fn close_second(&mut self) {
        // An empty second is still pushed, so a stall shows as a gap in the chart.
        let n = self.sec_latency.len();
        self.timeline.push(Point {
            second: self.second,
            requests: n,
            errors: self.sec_errors,
            p50_us: self.sec_latency.quantile(0.5),
            p99_us: self.sec_latency.quantile(0.99),
            max_us: self.sec_latency.max(),
            service_p99_us: self.sec_service.quantile(0.99),
        });
        self.sec_latency.reset();
        self.sec_service.reset();
        self.sec_errors = 0;
        self.second += 1;
    }
}

/// What a connection records between collector ticks.
#[derive(Default)]
struct Shard {
    latency: Histogram,
    service: Histogram,
    ok: u64,
    errors: u64,
    bytes: u64,
    status: BTreeMap<u16, u64>,
    error_kinds: BTreeMap<&'static str, u64>,
}

struct Ctx {
    plan: Plan,
    uri: Uri,
    host_header: HeaderValue,
    addr: SocketAddr,
    start: Instant,
    end: Instant,
    next: AtomicU64,
    /// Send tickets released on schedule by the pacer thread (rate > 0).
    tickets: Arc<Semaphore>,
    stop: watch::Receiver<bool>,
}

pub struct Run {
    pub live: Arc<Mutex<Live>>,
    pub plan: Plan,
    /// Wall-clock start, Unix seconds. Names the run's export file, so
    /// exporting the same run twice overwrites one file.
    pub started_unix: u64,
    stop: watch::Sender<bool>,
    done: Arc<AtomicBool>,
}

impl Run {
    /// Ends the run early. In-flight requests are dropped, not counted.
    pub fn stop(&self) {
        let _ = self.stop.send(true);
    }

    pub fn is_finished(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }
}

const TICK: Duration = Duration::from_millis(250);

/// Starts a run on `rt` and returns at once. Setup errors (bad URL, DNS) are
/// returned here; failures during the run land in `Live::error_kinds`.
pub fn start(rt: &Handle, plan: Plan) -> Result<Run> {
    let (uri, authority) = plan.validate()?;
    let addr = rt
        .block_on(tokio::net::lookup_host(authority.clone()))
        .with_context(|| format!("could not resolve {authority}"))?
        .next()
        .ok_or_else(|| anyhow!("{authority} resolved to no address"))?;
    let host_header =
        HeaderValue::from_str(uri.authority().map(|a| a.as_str()).unwrap_or(&authority))?;

    let live = Arc::new(Mutex::new(Live::default()));
    let done = Arc::new(AtomicBool::new(false));
    let (stop_tx, stop_rx) = watch::channel(false);
    let shards: Vec<Arc<Mutex<Shard>>> = (0..plan.connections)
        .map(|_| Arc::new(Mutex::new(Shard::default())))
        .collect();

    let _guard = rt.enter();
    let start = Instant::now();
    let ctx = Arc::new(Ctx {
        end: start + plan.duration,
        plan: plan.clone(),
        uri,
        host_header,
        addr,
        start,
        next: AtomicU64::new(0),
        tickets: Arc::new(Semaphore::new(0)),
        stop: stop_rx,
    });

    if plan.rate > 0 {
        let (tickets, stop, n) = (ctx.tickets.clone(), ctx.stop.clone(), plan.connections);
        let (start, rate, duration) = (start.into_std(), plan.rate, plan.duration);
        std::thread::Builder::new()
            .name("surge-pacer".into())
            .spawn(move || pace(tickets, stop, start, rate, duration, n))?;
    }

    let mut workers = JoinSet::new();
    for shard in &shards {
        workers.spawn(worker(ctx.clone(), shard.clone()));
    }

    let (live2, done2) = (live.clone(), done.clone());
    rt.spawn(async move {
        let mut tick = tokio::time::interval_at(start + TICK, TICK);
        loop {
            tokio::select! {
                _ = tick.tick() => collect(&shards, &live2, start.elapsed(), false),
                next = workers.join_next() => {
                    match next {
                        Some(Err(e)) if e.is_panic() => {
                            live2.lock().unwrap().fatal = Some(format!("worker panicked: {e}"));
                        }
                        Some(_) => {}
                        None => break,
                    }
                }
            }
        }
        collect(&shards, &live2, start.elapsed(), true);
        done2.store(true, Ordering::Release);
    });

    let started_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Ok(Run {
        started_unix,
        live,
        plan,
        stop: stop_tx,
        done,
    })
}

fn collect(shards: &[Arc<Mutex<Shard>>], live: &Mutex<Live>, elapsed: Duration, last: bool) {
    let mut live = live.lock().unwrap();
    for shard in shards {
        let mut s = shard.lock().unwrap();
        live.latency.merge(&s.latency);
        live.service.merge(&s.service);
        live.sec_latency.merge(&s.latency);
        live.sec_service.merge(&s.service);
        live.ok += s.ok;
        live.errors += s.errors;
        live.sec_errors += s.errors;
        live.bytes += s.bytes;
        for (k, v) in std::mem::take(&mut s.status) {
            *live.status.entry(k).or_default() += v;
        }
        for (k, v) in std::mem::take(&mut s.error_kinds) {
            *live.error_kinds.entry(k).or_default() += v;
        }
        s.latency.reset();
        s.service.reset();
        s.ok = 0;
        s.errors = 0;
        s.bytes = 0;
    }
    live.elapsed = elapsed;
    while (live.second + 1) * 1_000 <= elapsed.as_millis() as u64 {
        live.close_second();
    }
    if last {
        if !live.sec_latency.is_empty() || live.sec_errors > 0 {
            live.close_second();
        }
        live.finished = true;
    }
}

/// Releases send tickets on schedule: ticket `i` at `start + i / rate`.
///
/// This runs on its own OS thread because tokio's timer wakes on the OS tick,
/// 15.6 ms on Windows, and a request sent late by surge would be counted as
/// server latency. `std::thread::sleep` uses high-resolution timers, and any
/// oversleep is caught up by releasing every ticket that has come due.
fn pace(
    tickets: Arc<Semaphore>,
    stop: watch::Receiver<bool>,
    start: std::time::Instant,
    rate: u64,
    duration: Duration,
    connections: usize,
) {
    let total = (duration.as_secs_f64() * rate as f64).ceil() as u64;
    let mut released = 0u64;
    while released < total {
        if *stop.borrow() || stop.has_changed().is_err() {
            return;
        }
        let elapsed = start.elapsed().as_secs_f64();
        let due_now = ((elapsed * rate as f64).floor() as u64 + 1).min(total);
        if due_now > released {
            tickets.add_permits((due_now - released) as usize);
            released = due_now;
        }
        let next = start + Duration::from_secs_f64(released as f64 / rate as f64);
        let wait = next.saturating_duration_since(std::time::Instant::now());
        std::thread::sleep(wait.min(Duration::from_millis(50)));
    }
    // One extra ticket per connection: each worker takes it, sees its index is
    // past the end, and exits instead of waiting forever.
    tickets.add_permits(connections);
}

type Sender = SendRequest<Full<Bytes>>;

async fn connect(ctx: &Ctx) -> Result<Sender, &'static str> {
    let tcp = TcpStream::connect(ctx.addr).await.map_err(|_| "connect")?;
    let _ = tcp.set_nodelay(true);
    let (sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tcp))
        .await
        .map_err(|_| "connect")?;
    tokio::spawn(async move {
        let _ = conn.await;
    });
    Ok(sender)
}

async fn send(ctx: &Ctx, sender: &mut Sender) -> Result<(u16, u64), &'static str> {
    let mut req = Request::builder()
        .method(ctx.plan.method.clone())
        .uri(ctx.uri.path_and_query().map(|p| p.as_str()).unwrap_or("/"))
        .header(hyper::header::HOST, ctx.host_header.clone());
    for (k, v) in &ctx.plan.headers {
        req = req.header(k, v);
    }
    let req = req
        .body(Full::new(ctx.plan.body.clone()))
        .map_err(|_| "request")?;
    sender.ready().await.map_err(|_| "io")?;
    let resp = sender.send_request(req).await.map_err(|_| "io")?;
    let status = resp.status().as_u16();
    let body = resp.into_body().collect().await.map_err(|_| "io")?;
    Ok((status, body.to_bytes().len() as u64))
}

async fn worker(ctx: Arc<Ctx>, shard: Arc<Mutex<Shard>>) {
    let mut stop = ctx.stop.clone();
    let mut sender: Option<Sender> = None;
    let rate = ctx.plan.rate;
    loop {
        if *stop.borrow() {
            return;
        }
        let due = if rate == 0 {
            if Instant::now() >= ctx.end {
                return;
            }
            None
        } else {
            tokio::select! {
                t = ctx.tickets.acquire() => match t {
                    Ok(t) => t.forget(),
                    Err(_) => return,
                },
                _ = stop.changed() => return,
            }
            let i = ctx.next.fetch_add(1, Ordering::Relaxed);
            let due = ctx.start + Duration::from_secs_f64(i as f64 / rate as f64);
            if due >= ctx.end {
                return;
            }
            Some(due)
        };

        let sent = Instant::now();
        let outcome = tokio::select! {
            r = tokio::time::timeout(ctx.plan.timeout, async {
                if sender.is_none() {
                    sender = Some(connect(&ctx).await?);
                }
                send(&ctx, sender.as_mut().unwrap()).await
            }) => r.unwrap_or(Err("timeout")),
            _ = stop.changed() => return,
        };
        let done = Instant::now();
        let latency = (done - due.unwrap_or(sent)).as_micros() as u64;
        let service = (done - sent).as_micros() as u64;

        {
            let mut s = shard.lock().unwrap();
            s.latency.record(latency);
            s.service.record(service);
            match outcome {
                Ok((status, bytes)) => {
                    s.ok += 1;
                    s.bytes += bytes;
                    *s.status.entry(status).or_default() += 1;
                }
                Err(kind) => {
                    s.errors += 1;
                    *s.error_kinds.entry(kind).or_default() += 1;
                }
            }
        }
        if let Err(kind) = outcome {
            sender = None;
            if kind == "connect" {
                // Don't spin on a dead server; the schedule keeps its due
                // times, so the backoff still counts against latency.
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    }
}

/// The result of a run, written by `--json` and shown on the done screen.
#[derive(Debug, Serialize)]
pub struct Summary {
    pub url: String,
    pub method: String,
    pub target_rate: u64,
    pub connections: usize,
    pub seconds: f64,
    pub requests: u64,
    pub ok: u64,
    pub errors: u64,
    pub achieved_rate: f64,
    pub bytes: u64,
    pub latency_us: Percentiles,
    pub service_us: Percentiles,
    pub status: BTreeMap<u16, u64>,
    pub error_kinds: BTreeMap<&'static str, u64>,
    pub timeline: Vec<Point>,
}

#[derive(Debug, Serialize)]
pub struct Percentiles {
    pub p50: u64,
    pub p90: u64,
    pub p99: u64,
    pub p999: u64,
    pub max: u64,
    pub mean: f64,
}

impl Percentiles {
    pub fn of(h: &Histogram) -> Self {
        Self {
            p50: h.quantile(0.5),
            p90: h.quantile(0.9),
            p99: h.quantile(0.99),
            p999: h.quantile(0.999),
            max: h.max(),
            mean: h.mean(),
        }
    }
}

impl Summary {
    pub fn new(plan: &Plan, live: &Live) -> Self {
        let seconds = live.elapsed.as_secs_f64();
        Self {
            url: plan.url.clone(),
            method: plan.method.to_string(),
            target_rate: plan.rate,
            connections: plan.connections,
            seconds,
            requests: live.requests(),
            ok: live.ok,
            errors: live.errors,
            achieved_rate: live.achieved_rate(plan.duration),
            bytes: live.bytes,
            latency_us: Percentiles::of(&live.latency),
            service_us: Percentiles::of(&live.service),
            status: live.status.clone(),
            error_kinds: live.error_kinds.clone(),
            timeline: live.timeline.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        for (s, ms) in [
            ("250ms", 250),
            ("30s", 30_000),
            ("2m", 120_000),
            ("1.5s", 1_500),
            ("5", 5_000),
        ] {
            assert_eq!(parse_duration(s).unwrap(), Duration::from_millis(ms), "{s}");
        }
        for bad in ["", "s", "10d", "-1s", "abc"] {
            assert!(parse_duration(bad).is_err(), "{bad}");
        }
    }
}
