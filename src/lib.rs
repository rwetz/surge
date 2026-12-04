// ╔══════════════════════════════════════╗
// ║  Ryan Wetzstein                      ║
// ║  Surge                               ║
// ║  2026                                ║
// ╚══════════════════════════════════════╝

//! Surge: an HTTP load tester for the terminal that measures latency from
//! each request's due time, so coordinated omission can't hide a stall.

pub mod app;
pub mod capture;
pub mod engine;
pub mod hist;
pub mod serve;
pub mod settings;
pub mod theme;
pub mod ui;
