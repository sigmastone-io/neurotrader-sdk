// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The plugin's side of the waist: what [`export_algorithms!`](crate::export_algorithms) generates
//! calls into here.
//!
//! An author writes an [`Adapter`] implementation and one macro invocation. Everything between that
//! and the `extern "C"` symbols the host resolves — the handle, the panic barrier, the JSON on the
//! cold path, the record arrays on the hot one — is this module, so that an author writes no FFI and
//! so that every plugin gets the same barrier rather than each getting its own.
//!
//! # A handle is a pointer, and why it is not a registry
//!
//! [`install`] leaks a boxed [`Instance`] and reports its address. There is no table and no lock,
//! because the host guarantees at most one thread inside a given handle at a time (`doc/10. algorithm-plugins.md`
//! §6-7) and a `HashMap` behind a `Mutex` would be paid on every candle of every backtest to insure
//! against a host that is already out of contract. A handle this library did not issue is undefined
//! behaviour in exactly the way passing a bad pointer to any C library is; the magic word catches the
//! cases that are catchable.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use neurotrader_market_data::{AssetId, Ticker, TickerId};
use serde_json::Value;

use crate::abi::frame;
use crate::abi::manifest::Manifest;
use crate::abi::method::Method;
use crate::abi::record::{AbiError, NtAction};
use crate::abi::setup::SetupRequest;
use crate::abi::status::Status;
use crate::abi::tool;
use crate::analysis::{ToolDefinition, ToolId};
use crate::quant::OHLC;
use crate::quant::algorithm::{Adapter, AlgorithmError, AlgorithmId, Definition};
use crate::quant::indicators::{IndicatorError, IndicatorSet};
use crate::trading::{AccountView, Holding, Order};

/// Stamped at the head of every [`Instance`] so that a handle which is merely stale or wrong, rather
/// than wild, is refused instead of interpreted.
const MAGIC: u64 = 0x4e54_5f49_4e53_5401;

/// One live algorithm instance, and the scratch space its `step` reuses.
///
/// The scratch is the point. `step` runs once per candle for millions of candles, and the trait it
/// is calling takes maps and slices; rebuilding those from scratch each time would allocate several
/// times per candle for containers whose capacity never really changes. They are cleared and refilled
/// instead, which keeps the capacity and leaves the hot path allocating nothing.
///
/// `repr(C)` so that the magic word is the first word. A handle may name a
/// [tool instance](tool::ToolInstance) instead, and the word is read before it is known which.
#[repr(C)]
pub struct Instance {
    magic: u64,
    adapter: Box<dyn Adapter>,
    holdings: HashMap<AssetId, Holding>,
    market: HashMap<TickerId, OHLC>,
    orders: Vec<Order>,
    account: AccountView,
    actions: Vec<NtAction>,
    values: Vec<f64>,

    /// Whether [`actions`](Self::actions) and [`values`](Self::values) hold a reply the host has not
    /// managed to read yet.
    ///
    /// **`Step` is the one method that is not idempotent**, and this is what keeps the
    /// buffer-too-small protocol from breaking it. Every other call can be repeated: asking twice
    /// for the parameters gives the same parameters. Asking twice for a step would run the strategy
    /// twice on one candle — advancing a schedule, drawing from a generator, moving a state machine
    /// — and the second answer would be a different, wrong one. So a step whose reply does not fit
    /// keeps the reply, and the host's retry is served from here without the algorithm being
    /// touched.
    reply_pending: bool,

    /// How many series the host listed at `Setup`, for an algorithm whose indicators the host computes, and `None` for one that computes
    /// its own. Every step's tail is held to it.
    hosted: Option<usize>,
}

/// Takes ownership of a constructed algorithm and returns the handle the host will address it by.
///
/// The seed is applied here rather than left to the caller because it must arrive before
/// `initialize`, and `nt_instance_new` is the only moment that is guaranteed to be before anything
/// else this instance does.
pub fn install(mut adapter: Box<dyn Adapter>, seed: u64) -> u64 {
    adapter.seed(seed);
    let hosted = adapter.definition().host_indicators.then_some(0);
    let instance = Box::new(Instance {
        magic: MAGIC,
        adapter,
        holdings: HashMap::new(),
        market: HashMap::new(),
        orders: Vec::new(),
        account: AccountView::default(),
        actions: Vec::new(),
        values: Vec::new(),
        reply_pending: false,
        hosted,
    });
    Box::into_raw(instance) as u64
}

/// Borrows the instance a handle names.
///
/// # Safety
///
/// `handle` must be one [`install`] returned and [`free`] has not yet been given.
unsafe fn borrow<'a>(handle: u64) -> Result<&'a mut Instance, Status> {
    if handle == 0 {
        return Err(Status::InvalidHandle);
    }
    let instance = unsafe { &mut *(handle as *mut Instance) };
    if instance.magic != MAGIC {
        return Err(Status::InvalidHandle);
    }
    Ok(instance)
}

/// Whether a handle names a tool instance and not an algorithm's.
///
/// # Safety
///
/// As [`borrow`]. Both kinds of instance are `repr(C)` with the magic word first, so reading that
/// one word is sound whichever the handle names.
unsafe fn is_tool(handle: u64) -> bool {
    handle != 0 && unsafe { *(handle as *const u64) } == tool::MAGIC
}

/// Drops the instance a handle names.
///
/// The magic word is cleared first, so that a second free of the same handle is refused rather than
/// dropping freed memory — the one double-free this design can actually catch.
///
/// # Safety
///
/// As [`borrow`].
pub unsafe fn free(handle: u64) -> i32 {
    guard(|| {
        if unsafe { is_tool(handle) } {
            return unsafe { tool::free(handle) };
        }
        let instance = match unsafe { borrow(handle) } {
            Ok(instance) => instance,
            Err(status) => return status.as_raw(),
        };
        instance.magic = 0;
        drop(unsafe { Box::from_raw(handle as *mut Instance) });
        Status::Ok.as_raw()
    })
}

/// Runs `body` with the unwind barrier every export must have.
///
/// Unwinding across `extern "C"` is undefined behaviour, so a panic is caught here and reported as
/// [`Status::Panicked`]. This cannot make the instance usable again — what an author's invariants
/// were mid-panic is not knowable from here — it only keeps the engine alive to say so.
///
/// A plugin built with `panic = "abort"` has no unwinding to catch and will take the host down. The
/// manifest cannot detect that, which is why it is written down rather than checked.
pub fn guard<F: FnOnce() -> i32>(body: F) -> i32 {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(status) => status,
        Err(_) => Status::Panicked.as_raw(),
    }
}

/// Writes a payload into the host's buffer, or reports the length it would have needed.
///
/// # Safety
///
/// `out` must be valid for `capacity` bytes and `out_len` must be a valid pointer.
pub unsafe fn write_out(payload: &[u8], out: *mut u8, capacity: usize, out_len: *mut usize) -> i32 {
    if out_len.is_null() {
        return Status::InvalidInput.as_raw();
    }
    // Reported whether or not it fits: on the short path it is what the host grows to, and on the
    // long path it is how much of the buffer it should read.
    unsafe { *out_len = payload.len() };
    if payload.len() > capacity {
        return Status::BufferTooSmall.as_raw();
    }
    if !payload.is_empty() {
        if out.is_null() {
            return Status::InvalidInput.as_raw();
        }
        unsafe { std::ptr::copy_nonoverlapping(payload.as_ptr(), out, payload.len()) };
    }
    Status::Ok.as_raw()
}

/// Serializes the manifest for the library `name`, publishing these definitions. This is the whole
/// body of `nt_manifest`.
///
/// # Safety
///
/// As [`write_out`].
pub unsafe fn manifest(name: &str, algorithms: Vec<Definition>, out: *mut u8, capacity: usize, out_len: *mut usize) -> i32 {
    unsafe { manifest_with_tools(name, algorithms, Vec::new(), out, capacity, out_len) }
}

/// The same, for a library that publishes analysis tools as well, or only tools.
///
/// # Safety
///
/// As [`write_out`].
pub unsafe fn manifest_with_tools(
    name: &str,
    algorithms: Vec<Definition>,
    tools: Vec<ToolDefinition>,
    out: *mut u8,
    capacity: usize,
    out_len: *mut usize,
) -> i32 {
    guard(|| match serde_json::to_vec(&Manifest::new(name, algorithms).with_tools(tools)) {
        Ok(json) => unsafe { write_out(&json, out, capacity, out_len) },
        Err(_) => Status::Internal.as_raw(),
    })
}

/// The 16 raw bytes `nt_instance_new` names what it wants by, before it is known whether they name
/// an algorithm or a tool.
pub type RawId = [u8; 16];

/// Reads the id `nt_instance_new` was given.
///
/// # Safety
///
/// `id` must be valid for 16 bytes.
pub unsafe fn read_raw_id(id: *const u8) -> Result<RawId, Status> {
    if id.is_null() {
        return Err(Status::InvalidInput);
    }
    let mut raw = [0u8; 16];
    unsafe { std::ptr::copy_nonoverlapping(id, raw.as_mut_ptr(), 16) };
    Ok(raw)
}

/// Whether the bytes name this algorithm.
pub fn names_algorithm(raw: &RawId, id: &AlgorithmId) -> bool {
    AlgorithmId::from(uuid::Uuid::from_bytes(*raw)) == *id
}

/// Whether the bytes name this tool.
pub fn names_tool(raw: &RawId, id: &ToolId) -> bool {
    ToolId::from(uuid::Uuid::from_bytes(*raw)) == *id
}

/// Reads the 16 raw bytes `nt_instance_new` names its algorithm by.
///
/// # Safety
///
/// `id` must be valid for 16 bytes.
pub unsafe fn read_id(id: *const u8) -> Result<AlgorithmId, Status> {
    if id.is_null() {
        return Err(Status::InvalidInput);
    }
    let mut raw = [0u8; 16];
    unsafe { std::ptr::copy_nonoverlapping(id, raw.as_mut_ptr(), 16) };
    Ok(AlgorithmId::from(uuid::Uuid::from_bytes(raw)))
}

/// Reads an instance's parameters. An empty payload is `None`, which is what an algorithm with no
/// parameters is handed — not a JSON `null`, which would be a value the author has to distinguish.
///
/// # Safety
///
/// `params` must be valid for `len` bytes, or null when `len` is zero.
pub unsafe fn read_params(params: *const u8, len: usize) -> Result<Option<Value>, Status> {
    let payload = unsafe { input(params, len) }?;
    if payload.is_empty() {
        return Ok(None);
    }
    serde_json::from_slice(payload).map(Some).map_err(|_| Status::InvalidInput)
}

/// Borrows the host's input buffer. An empty payload is legitimate — several methods take none.
///
/// # Safety
///
/// `input` must be valid for `len` bytes, or null when `len` is zero.
unsafe fn input<'a>(input: *const u8, len: usize) -> Result<&'a [u8], Status> {
    if len == 0 {
        return Ok(&[]);
    }
    if input.is_null() {
        return Err(Status::InvalidInput);
    }
    Ok(unsafe { std::slice::from_raw_parts(input, len) })
}

/// Dispatches one call. This is the whole body of `nt_instance_call`.
///
/// # Safety
///
/// `handle` must be live, and the two buffers must match the lengths given.
pub unsafe fn call(handle: u64, method: u32, in_ptr: *const u8, in_len: usize, out: *mut u8, capacity: usize, out_len: *mut usize) -> i32 {
    guard(|| {
        let Some(method) = Method::from_raw(method) else {
            return Status::UnknownMethod.as_raw();
        };
        if unsafe { is_tool(handle) } {
            return match unsafe { input(in_ptr, in_len) } {
                Ok(payload) => unsafe { tool::call(handle, method, payload, out, capacity, out_len) },
                Err(status) => status.as_raw(),
            };
        }
        let instance = match unsafe { borrow(handle) } {
            Ok(instance) => instance,
            Err(status) => return status.as_raw(),
        };
        let payload = match unsafe { input(in_ptr, in_len) } {
            Ok(payload) => payload,
            Err(status) => return status.as_raw(),
        };

        match method {
            Method::Step => unsafe { step(instance, payload, out, capacity, out_len) },
            Method::Fills => unsafe { fills(instance, payload, out, capacity, out_len) },
            Method::Validate => match tickers(payload) {
                Ok(tickers) => match instance.adapter.validate(tickers) {
                    Ok(()) => unsafe { write_out(&[], out, capacity, out_len) },
                    Err(error) => unsafe { refuse(&error.to_string(), out, capacity, out_len) },
                },
                Err(status) => status.as_raw(),
            },
            Method::Setup if instance.hosted.is_some() => match serde_json::from_slice::<SetupRequest>(payload) {
                Ok(request) => match setup_hosted(instance, request) {
                    Ok(()) => unsafe { write_out(&[], out, capacity, out_len) },
                    Err(error) => unsafe { refuse(&error.to_string(), out, capacity, out_len) },
                },
                Err(_) => Status::InvalidInput.as_raw(),
            },
            Method::Setup => match serde_json::from_slice::<SetupRequest>(payload) {
                Ok(request) => {
                    instance.adapter.rules(&request.rules);
                    match instance.adapter.initialize(request.tickers) {
                        // The series names, in the order `Step` will report their values. The host
                        // derives the same list from the declaration and compares the two here, once,
                        // which is what makes the one unkeyed array of the hot path safe.
                        Ok(()) => match serde_json::to_vec(&instance.adapter.indicator_columns()) {
                            Ok(json) => unsafe { write_out(&json, out, capacity, out_len) },
                            Err(_) => Status::Internal.as_raw(),
                        },
                        Err(error) => unsafe { refuse(&error.to_string(), out, capacity, out_len) },
                    }
                }
                Err(_) => Status::InvalidInput.as_raw(),
            },
            Method::Parameters => unsafe { write_json(instance.adapter.parameters().as_ref(), out, capacity, out_len) },
            Method::Indicators => match instance.adapter.indicators() {
                Some(declaration) => unsafe { write_out(declaration.as_bytes(), out, capacity, out_len) },
                None => unsafe { write_out(&[], out, capacity, out_len) },
            },
            // The algorithm's own state alone where the host holds the indicators: it keeps them, and it writes the envelope.
            Method::StoreState => {
                let state = match instance.hosted {
                    Some(_) => instance.adapter.store_state(),
                    None => instance.adapter.capture(),
                };
                unsafe { write_json(state.as_ref(), out, capacity, out_len) }
            }
            Method::RestoreState => {
                let state: Value = match serde_json::from_slice(payload) {
                    Ok(state) => state,
                    Err(_) => return Status::InvalidInput.as_raw(),
                };
                let restored = match instance.hosted {
                    Some(_) => instance.adapter.restore_state(&state),
                    None => instance.adapter.restore(&state),
                };
                match restored {
                    Ok(()) => unsafe { write_out(&[], out, capacity, out_len) },
                    Err(error) => unsafe { refuse(&error.to_string(), out, capacity, out_len) },
                }
            }
            // A tool's method on an algorithm's instance: the host asked for what this instance
            // cannot do.
            Method::ToolCompute | Method::ToolBegin | Method::ToolStep | Method::ToolRead => Status::UnknownMethod.as_raw(),
        }
    })
}

/// Prepares an instance whose indicators the host computes: the same slot an algorithm's own set would be built into takes one that
/// waits for the host's values, so `setup` resolves its handles as it always does.
fn setup_hosted(instance: &mut Instance, request: SetupRequest) -> Result<(), AlgorithmError> {
    let count = request.series.len();
    match instance.adapter.indicator_set_mut() {
        Some(slot) => *slot = IndicatorSet::supplied(request.series),
        None if count > 0 => return Err(IndicatorError::NoStorage.into()),
        None => {}
    }
    instance.hosted = Some(count);
    instance.adapter.rules(&request.rules);
    instance.adapter.setup(request.tickers)
}

fn tickers(payload: &[u8]) -> Result<Vec<Ticker>, Status> {
    serde_json::from_slice(payload).map_err(|_| Status::InvalidInput)
}

/// An algorithm's own refusal, carried as its message rather than reduced to a code.
///
/// # Safety
///
/// As [`write_out`].
pub(crate) unsafe fn refuse(message: &str, out: *mut u8, capacity: usize, out_len: *mut usize) -> i32 {
    match unsafe { write_out(message.as_bytes(), out, capacity, out_len) } {
        // The refusal is the answer, so a successfully written message is still a refusal. A buffer
        // too small to hold it stays `BufferTooSmall`: the host will grow and ask again, and get the
        // same refusal with its message.
        code if code == Status::Ok.as_raw() => Status::Refused.as_raw(),
        code => code,
    }
}

/// An optional JSON value, or an empty payload for `None` — which is how every "this algorithm has
/// none" answer is spelled, rather than the four bytes of a JSON `null`.
///
/// # Safety
///
/// As [`write_out`].
unsafe fn write_json(value: Option<&Value>, out: *mut u8, capacity: usize, out_len: *mut usize) -> i32 {
    let Some(value) = value else {
        return unsafe { write_out(&[], out, capacity, out_len) };
    };
    match serde_json::to_vec(value) {
        Ok(json) => unsafe { write_out(&json, out, capacity, out_len) },
        Err(_) => Status::Internal.as_raw(),
    }
}

/// The executions since the last step, decoded in place and handed to the algorithm. Nothing comes
/// back: the reply is empty, and a strategy with no interest has inherited the no-op.
///
/// # Safety
///
/// As [`call`].
unsafe fn fills(instance: &mut Instance, payload: &[u8], out: *mut u8, capacity: usize, out_len: *mut usize) -> i32 {
    let records = match frame::decode_fills(payload) {
        Ok(records) => records,
        Err(_) => return Status::InvalidInput.as_raw(),
    };
    let mut reports = Vec::with_capacity(records.len());
    for record in records {
        match record.report() {
            Ok(report) => reports.push(report),
            Err(_) => return Status::InvalidInput.as_raw(),
        }
    }
    instance.adapter.fills(&reports);
    unsafe { write_out(&[], out, capacity, out_len) }
}

/// The hot path: decode the arrays in place, refill the scratch, run one candle, encode the reply.
///
/// # Safety
///
/// As [`call`].
unsafe fn step(instance: &mut Instance, payload: &[u8], out: *mut u8, capacity: usize, out_len: *mut usize) -> i32 {
    // A reply already computed and not yet delivered is delivered again. The host is retrying with a
    // bigger buffer, and re-running the strategy would make this candle happen twice — see
    // `reply_pending`. The incoming payload is ignored precisely because it is the same candle.
    if !instance.reply_pending {
        let request = match frame::decode_request(payload) {
            Ok(request) => request,
            Err(_) => return Status::InvalidInput.as_raw(),
        };

        // Before anything is moved: a tail of another length is a host and a plugin that disagree about which value is which series.
        if instance.hosted.is_some_and(|series| series != request.indicators.len()) {
            return Status::InvalidInput.as_raw();
        }

        instance.market.clear();
        for record in request.candles {
            match record.candle() {
                Ok(candle) => {
                    instance.market.insert(record.ticker_id(), candle);
                }
                Err(_) => return Status::InvalidInput.as_raw(),
            }
        }
        instance.holdings.clear();
        for record in request.holdings {
            match record.holding() {
                Ok(holding) => {
                    instance.holdings.insert(record.asset_id(), holding);
                }
                Err(_) => return Status::InvalidInput.as_raw(),
            }
        }
        instance.orders.clear();
        for record in request.orders {
            match record.order() {
                Ok(order) => instance.orders.push(order),
                Err(_) => return Status::InvalidInput.as_raw(),
            }
        }
        instance.account = match request.account.view(request.liabilities) {
            Ok(account) => account,
            Err(_) => return Status::InvalidInput.as_raw(),
        };

        // `run` and not `step`: the provided body is what feeds this candle to the declared
        // indicators before the strategy sees anything, and it is the plugin's side of the wall that
        // owns it.
        // Where the host computes them it has fed the candle already, and what is left is to put its values in place.
        let actions = if instance.hosted.is_some() {
            if let Some(set) = instance.adapter.indicator_set_mut() {
                set.supply(request.indicators);
            }
            instance
                .adapter
                .step(&instance.holdings, &instance.orders, &instance.market, &instance.account)
        } else {
            instance
                .adapter
                .run(&instance.holdings, &instance.orders, &instance.market, &instance.account)
        };
        instance.actions.clear();
        instance.actions.extend(actions.iter().map(NtAction::from_action));
        // The host records the series, and does not need its own values back.
        instance.values = match instance.hosted {
            Some(_) => Vec::new(),
            None => instance.adapter.indicator_values(),
        };
        instance.reply_pending = true;
    }

    let needed = frame::reply_len(instance.actions.len(), instance.values.len());
    if out_len.is_null() {
        return Status::InvalidInput.as_raw();
    }
    unsafe { *out_len = needed };
    if needed > capacity {
        return Status::BufferTooSmall.as_raw();
    }
    if out.is_null() {
        return Status::InvalidInput.as_raw();
    }

    let buffer = unsafe { std::slice::from_raw_parts_mut(out, capacity) };
    match frame::encode_reply(&instance.actions, &instance.values, buffer) {
        Ok(_) => {
            instance.reply_pending = false;
            Status::Ok.as_raw()
        }
        Err(AbiError::Misaligned) => Status::InvalidInput.as_raw(),
        Err(_) => Status::Internal.as_raw(),
    }
}
