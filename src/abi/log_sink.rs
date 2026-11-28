// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! Getting a plugin's log events to the host's subscriber.
//!
//! A plugin is a separate dynamic library, so it has **its own copy of `tracing`'s global
//! dispatcher**. Re-exporting `tracing` from this crate makes a plugin link the same *source*, not
//! the same *static*: events emitted in a plugin never reach the engine's subscriber, and a plugin
//! that logs without this installed logs into a void.
//!
//! The fix is one function pointer. The host passes it at load through `nt_set_log_sink`, this
//! module installs a subscriber on the plugin's side that forwards to it, and the engine sees the
//! events under the right target. Nothing is serialized and nothing is allocated across the
//! boundary — the two string slices point into the plugin's own memory and are only read for the
//! duration of the call.

use std::fmt;
use std::sync::OnceLock;

use tracing::field::{Field, Visit};
use tracing::{Event, Metadata, Subscriber, span};

use crate::abi::status::Status;

/// The callback a host installs.
///
/// `level` is [`ERROR`](level::ERROR) through [`TRACE`](level::TRACE); the two `(pointer, length)`
/// pairs are UTF-8 and are valid only for the duration of the call. The host must not retain them.
///
/// It must not panic and must not call back into the plugin: it is invoked from inside whatever the
/// plugin was doing, which may be the middle of a `step`.
pub type NtLogFn = extern "C" fn(level: u32, target: *const u8, target_len: usize, message: *const u8, message_len: usize);

/// The level values the callback receives. Ordered as `tracing`'s are, most severe first.
pub mod level {
    pub const ERROR: u32 = 1;
    pub const WARN: u32 = 2;
    pub const INFO: u32 = 3;
    pub const DEBUG: u32 = 4;
    pub const TRACE: u32 = 5;
}

static SINK: OnceLock<NtLogFn> = OnceLock::new();

/// Installs the host's sink as this library's subscriber. This is the whole body of
/// `nt_set_log_sink`.
///
/// Once only, for the life of this loaded copy of the library. That matches the host: it installs
/// the sink right after loading, and a library it loads again after an unload is a fresh copy with
/// a fresh `SINK`, since every file it opens is a path the process has not opened before. A second
/// call is [`Status::Internal`] rather than a silent replacement: two hosts in one process is not a
/// situation this design has, so a second call means something has gone wrong rather than that a
/// swap was wanted.
pub fn install(sink: NtLogFn) -> i32 {
    if SINK.set(sink).is_err() {
        return Status::Internal.as_raw();
    }
    match tracing::subscriber::set_global_default(SinkSubscriber) {
        Ok(()) => Status::Ok.as_raw(),
        Err(_) => Status::Internal.as_raw(),
    }
}

/// A subscriber that forwards events and ignores spans.
///
/// Spans are deliberately not carried across. They would need an identity the host could correlate,
/// which means a second vocabulary at the boundary for something no algorithm has asked for — an
/// algorithm's logging is a handful of events per run, not a traced call graph. Adding them later is
/// additive; guessing at them now is a shape to maintain.
struct SinkSubscriber;

impl Subscriber for SinkSubscriber {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        // Filtering is the host's, and it has the vocabulary for it: the engine builds its
        // `EnvFilter` from its own target list. Deciding here would apply a second, invisible filter
        // that no configuration can see.
        true
    }

    fn new_span(&self, _span: &span::Attributes<'_>) -> span::Id {
        // One id for every span, since none of them are tracked. Ids must be non-zero.
        span::Id::from_u64(1)
    }

    fn record(&self, _span: &span::Id, _values: &span::Record<'_>) {}

    fn record_follows_from(&self, _span: &span::Id, _follows: &span::Id) {}

    fn event(&self, event: &Event<'_>) {
        let Some(sink) = SINK.get() else {
            return;
        };
        let mut message = Message(String::new());
        event.record(&mut message);

        let metadata = event.metadata();
        let level = match *metadata.level() {
            tracing::Level::ERROR => level::ERROR,
            tracing::Level::WARN => level::WARN,
            tracing::Level::INFO => level::INFO,
            tracing::Level::DEBUG => level::DEBUG,
            tracing::Level::TRACE => level::TRACE,
        };
        let target = metadata.target();
        sink(level, target.as_ptr(), target.len(), message.0.as_ptr(), message.0.len());
    }

    fn enter(&self, _span: &span::Id) {}

    fn exit(&self, _span: &span::Id) {}
}

/// Pulls the event's message out and leaves its other fields behind.
///
/// One string rather than a field map, because that is what the host's own log lines are: the
/// engine's convention is that entity ids lead the message text, not that they are structured
/// fields. A plugin whose events arrived in a different shape would be the only source in the log
/// that needed different handling.
struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{:?}", value);
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.0 = value.to_owned();
        }
    }
}
