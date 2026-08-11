//! Logging vocabulary shared with the host.
//!
//! The SDK does not install a subscriber — the engine owns that. What it provides is the one target
//! an algorithm is expected to log under, and a re-export of the `tracing` crate the host was built
//! against, so a plugin's events reach the host's subscriber instead of a second, unconfigured one.

pub mod targets;
