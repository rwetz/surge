// ╔══════════════════════════════════════╗
// ║  Ryan Wetzstein                      ║
// ║  Surge                               ║
// ║  2026                                ║
// ╚══════════════════════════════════════╝

//! `surge serve`: a tiny HTTP server to point load at, with an optional
//! periodic stall (like a GC pause or a lock convoy). It exists so the
//! coordinated-omission benchmark is reproducible on any machine: the stall is
//! the last `stall_for` of every `stall_every`, and every request that arrives
//! inside it is held until the stall ends.

use std::convert::Infallible;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::Full;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;
use tokio::time::Instant;

#[derive(Debug, Clone, Copy)]
pub struct ServeConfig {
    pub delay: Duration,
    pub stall_every: Option<Duration>,
    pub stall_for: Duration,
}

impl ServeConfig {
    /// How long a request arriving `since_start` into the run waits for the
    /// current stall to end (zero outside a stall).
    pub fn stall_wait(&self, since_start: Duration) -> Duration {
        let Some(every) = self.stall_every.filter(|e| !e.is_zero()) else {
            return Duration::ZERO;
        };
        let stall = self.stall_for.min(every);
        let phase = Duration::from_nanos((since_start.as_nanos() % every.as_nanos()) as u64);
        if phase + stall >= every {
            every - phase
        } else {
            Duration::ZERO
        }
    }
}

pub async fn serve(listener: TcpListener, cfg: ServeConfig) -> std::io::Result<()> {
    let start = Instant::now();
    loop {
        let (tcp, _) = listener.accept().await?;
        let _ = tcp.set_nodelay(true);
        tokio::spawn(async move {
            let svc = service_fn(move |_req: Request<hyper::body::Incoming>| async move {
                let wait = cfg.stall_wait(start.elapsed()) + cfg.delay;
                if !wait.is_zero() {
                    tokio::time::sleep(wait).await;
                }
                Ok::<_, Infallible>(Response::new(Full::new(Bytes::from_static(b"ok\n"))))
            });
            let _ = http1::Builder::new()
                .serve_connection(TokioIo::new(tcp), svc)
                .await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stall_is_the_end_of_each_period() {
        let cfg = ServeConfig {
            delay: Duration::ZERO,
            stall_every: Some(Duration::from_secs(10)),
            stall_for: Duration::from_secs(1),
        };
        let ms = Duration::from_millis;
        assert_eq!(cfg.stall_wait(ms(0)), Duration::ZERO);
        assert_eq!(cfg.stall_wait(ms(8_999)), Duration::ZERO);
        assert_eq!(cfg.stall_wait(ms(9_000)), ms(1_000));
        assert_eq!(cfg.stall_wait(ms(9_750)), ms(250));
        assert_eq!(cfg.stall_wait(ms(19_500)), ms(500));
    }
}
