//! Configurable, single-purpose container health prober.
//!
//! Targets come only from a trusted config file, never from the command
//! line, and nothing a probe reads is ever emitted.

pub mod args;
pub mod config;
pub mod duration;
pub mod eval;
pub mod net;
pub mod probe;
pub mod trust;

pub const DEFAULT_CONFIG: &str = "/etc/healthcheck.yaml";

pub const EXIT_HEALTHY: i32 = 0;
pub const EXIT_UNHEALTHY: i32 = 1;
/// Docker reserves exit code 2 for healthchecks.
pub const EXIT_ERROR: i32 = 3;
