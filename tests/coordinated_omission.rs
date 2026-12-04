// ╔══════════════════════════════════════╗
// ║  Ryan Wetzstein                      ║
// ║  Surge                               ║
// ║  2026                                ║
// ╚══════════════════════════════════════╝

//! The claim the whole tool rests on: during a server stall, latency timed
//! from the due time shows the stall, while service time (what a closed-loop
//! tester reports) mostly doesn't. Margins are wide on purpose: the stall is
//! 400 ms and the threshold is 100 ms.

use std::time::Duration;

use surge::engine::{self, Plan};
use surge::serve::{self, ServeConfig};

#[test]
fn stall_shows_in_latency_not_service_time() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let cfg = ServeConfig {
        delay: Duration::ZERO,
        stall_every: Some(Duration::from_millis(1_200)),
        stall_for: Duration::from_millis(400),
    };
    rt.spawn(serve::serve(listener, cfg));

    let mut plan = Plan::new(&format!("http://127.0.0.1:{port}/"));
    plan.rate = 200;
    plan.connections = 4;
    plan.duration = Duration::from_millis(1_200);
    let run = engine::start(rt.handle(), plan).unwrap();
    while !run.is_finished() {
        std::thread::sleep(Duration::from_millis(20));
    }

    let live = run.live.lock().unwrap();
    assert_eq!(live.errors, 0, "{:?}", live.error_kinds);
    assert!(live.requests() >= 200, "only {} requests", live.requests());
    let latency_p90 = live.latency.quantile(0.9);
    let service_p90 = live.service.quantile(0.9);
    assert!(
        latency_p90 > 100_000,
        "latency p90 {latency_p90}µs should show the stall"
    );
    assert!(
        service_p90 < 100_000,
        "service p90 {service_p90}µs should hide it"
    );
}
