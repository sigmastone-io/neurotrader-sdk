// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! How `Step`'s arrays are laid out in a buffer.
//!
//! A count header followed by the arrays, back to back, with no separators and no padding between
//! them — every record is a multiple of 8 bytes, so each array begins aligned if the buffer does.
//!
//! # Buffers are 8-aligned, by contract
//!
//! Both the input and output buffers of [`Method::Step`](super::Method::Step) must be aligned to 8
//! bytes. That is what lets both sides read the arrays in place rather than copying every record
//! out, which on a path that runs once per candle is the difference the fixed layouts exist for.
//! [`AlignedBuffer`] is what a host should hold; a misaligned buffer is refused rather than read,
//! because reading it would be undefined behaviour and the check costs one comparison per call.

use std::alloc::{Layout, alloc_zeroed, dealloc};
use std::ptr::NonNull;

use crate::abi::record::{AbiError, NtAccount, NtAction, NtCandle, NtFill, NtHolding, NtLiability, NtOrderView};

/// The alignment every `Step` buffer must satisfy.
pub const BUFFER_ALIGN: usize = 8;

/// What the host sends: how many of each array follows.
///
/// The arrays come in the order of the fields, then one [`NtAccount`] record, then the liabilities.
/// `liability_count` sits in what was the header's padding word, and the account record follows the
/// arrays a version-2 plugin reads, so a request from a host that predates margin is one with no
/// account and no liabilities, and a request to a plugin that predates them is one whose tail it
/// never looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(C)]
pub struct StepRequestHeader {
    pub candle_count: u32,
    pub holding_count: u32,
    pub order_count: u32,
    pub liability_count: u32,
}

const _: () = assert!(size_of::<StepRequestHeader>() == 16);

/// What the plugin sends back: the actions it wants taken, then one value per declared series.
///
/// `indicator_count` is checked against the series the declaration promised on every reply. It is
/// the only array with no key of its own, so a count that has changed mid-run is the only signal
/// that the values have stopped meaning what their column names say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(C)]
pub struct StepReplyHeader {
    pub action_count: u32,
    pub indicator_count: u32,
    pub _pad: u64,
}

const _: () = assert!(size_of::<StepReplyHeader>() == 16);

impl StepRequestHeader {
    /// How many bytes the three arrays a version-2 plugin reads occupy, header included.
    pub const fn arrays_len(&self) -> usize {
        size_of::<Self>()
            + self.candle_count as usize * size_of::<NtCandle>()
            + self.holding_count as usize * size_of::<NtHolding>()
            + self.order_count as usize * size_of::<NtOrderView>()
    }

    /// How many bytes a request with these counts occupies, account record and liabilities included.
    pub const fn encoded_len(&self) -> usize {
        self.arrays_len() + size_of::<NtAccount>() + self.liability_count as usize * size_of::<NtLiability>()
    }
}

impl StepReplyHeader {
    /// How many bytes a reply with these counts occupies.
    pub const fn encoded_len(&self) -> usize {
        size_of::<Self>() + self.action_count as usize * size_of::<NtAction>() + self.indicator_count as usize * size_of::<f64>()
    }
}

/// What the host sends with [`Method::Fills`](super::Method::Fills): how many records follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(C)]
pub struct FillsHeader {
    pub fill_count: u32,
    pub _pad: [u32; 3],
}

const _: () = assert!(size_of::<FillsHeader>() == 16);

impl FillsHeader {
    /// How many bytes a payload with this count occupies.
    pub const fn encoded_len(&self) -> usize {
        size_of::<Self>() + self.fill_count as usize * size_of::<NtFill>()
    }
}

/// The bytes one `Fills` payload occupies, for the given count.
pub const fn fills_len(fills: usize) -> usize {
    size_of::<FillsHeader>() + fills * size_of::<NtFill>()
}

/// Writes a `Fills` payload into `out`, which must be at least [`fills_len`] bytes and 8-aligned.
///
/// The records must already be sorted by order id, then by time — the host's half of the contract,
/// for the reason the `Step` arrays are sorted.
pub fn encode_fills(fills: &[NtFill], out: &mut [u8]) -> Result<usize, AbiError> {
    let header = FillsHeader {
        fill_count: fills.len() as u32,
        _pad: [0; 3],
    };
    let needed = header.encoded_len();
    check(out, needed)?;
    let at = write_one(out, 0, &header);
    Ok(write_all(out, at, fills))
}

/// Reads a `Fills` payload back, borrowing the records in place.
pub fn decode_fills(input: &[u8]) -> Result<&[NtFill], AbiError> {
    check(input, size_of::<FillsHeader>())?;
    let header: FillsHeader = read_one(input, 0);
    let needed = header.encoded_len();
    if input.len() < needed {
        return Err(AbiError::LengthMismatch {
            expected: needed,
            actual: input.len(),
        });
    }
    let mut at = size_of::<FillsHeader>();
    Ok(read_all::<NtFill>(input, &mut at, header.fill_count as usize))
}

/// The bytes one `Step` request occupies, for the given counts. The account record is always there.
pub const fn request_len(candles: usize, holdings: usize, orders: usize, liabilities: usize) -> usize {
    size_of::<StepRequestHeader>()
        + candles * size_of::<NtCandle>()
        + holdings * size_of::<NtHolding>()
        + orders * size_of::<NtOrderView>()
        + size_of::<NtAccount>()
        + liabilities * size_of::<NtLiability>()
}

/// The bytes one `Step` reply occupies, for the given counts.
pub const fn reply_len(actions: usize, indicators: usize) -> usize {
    size_of::<StepReplyHeader>() + actions * size_of::<NtAction>() + indicators * size_of::<f64>()
}

/// Writes a request into `out`, which must be at least [`request_len`] bytes and 8-aligned.
///
/// The arrays must already be in the order the contract requires: holdings, candles and liabilities
/// sorted by their UUID, open orders in the broker's queue order. This function does not sort — it
/// is called once per candle, and sorting here would hide a host that is rebuilding its arrays every
/// time rather than keeping them sorted.
pub fn encode_request(
    candles: &[NtCandle],
    holdings: &[NtHolding],
    orders: &[NtOrderView],
    account: &NtAccount,
    liabilities: &[NtLiability],
    out: &mut [u8],
) -> Result<usize, AbiError> {
    let header = StepRequestHeader {
        candle_count: candles.len() as u32,
        holding_count: holdings.len() as u32,
        order_count: orders.len() as u32,
        liability_count: liabilities.len() as u32,
    };
    let needed = header.encoded_len();
    check(out, needed)?;

    let mut at = write_one(out, 0, &header);
    at = write_all(out, at, candles);
    at = write_all(out, at, holdings);
    at = write_all(out, at, orders);
    at = write_one(out, at, account);
    at = write_all(out, at, liabilities);
    Ok(at)
}

/// Appends the values of the series the host computes to a request that [`encode_request`] wrote, and returns the new length.
///
/// `written` is what `encode_request` returned. The values follow the liabilities, one `f64` per series in the order `Setup` listed
/// them, `NaN` for one that is warming up. There is no count in the header: both sides know it since `Setup`, and the plugin holds the
/// length of the tail to it. Sent only to an algorithm whose
/// [`Definition::host_indicators`](crate::quant::algorithm::Definition::host_indicators) is set, so no other plugin meets the tail.
pub fn append_indicators(written: usize, values: &[f64], out: &mut [u8]) -> Result<usize, AbiError> {
    check(out, written + size_of_val(values))?;
    Ok(write_all(out, written, values))
}

/// A `Step` request, borrowed out of the host's buffer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepRequest<'a> {
    pub candles: &'a [NtCandle],
    pub holdings: &'a [NtHolding],
    pub orders: &'a [NtOrderView],
    /// `None` from a host built before margin, which sent the three arrays and nothing after them.
    /// The plugin's side reads that as a spot account.
    pub account: Option<&'a NtAccount>,
    pub liabilities: &'a [NtLiability],
    /// What follows the liabilities: the values of the series the host computes, or nothing. Whoever reads them holds their number to
    /// the series `Setup` listed, since no count travels with them.
    pub indicators: &'a [f64],
}

/// Reads a request back, borrowing the arrays in place.
///
/// The three arrays are required and sized by the header. The account record and the liabilities
/// behind them are read when the payload carries them, and a payload that ends with the arrays is
/// accepted as one from a host that predates them.
pub fn decode_request(input: &[u8]) -> Result<StepRequest<'_>, AbiError> {
    check(input, size_of::<StepRequestHeader>())?;
    let header: StepRequestHeader = read_one(input, 0);
    let arrays = header.arrays_len();
    if input.len() < arrays {
        return Err(AbiError::LengthMismatch {
            expected: arrays,
            actual: input.len(),
        });
    }

    let mut at = size_of::<StepRequestHeader>();
    let candles = read_all::<NtCandle>(input, &mut at, header.candle_count as usize);
    let holdings = read_all::<NtHolding>(input, &mut at, header.holding_count as usize);
    let orders = read_all::<NtOrderView>(input, &mut at, header.order_count as usize);

    if input.len() == arrays {
        return Ok(StepRequest {
            candles,
            holdings,
            orders,
            account: None,
            liabilities: &[],
            indicators: &[],
        });
    }
    let needed = header.encoded_len();
    if input.len() < needed {
        return Err(AbiError::LengthMismatch {
            expected: needed,
            actual: input.len(),
        });
    }
    let account = read_ref::<NtAccount>(input, &mut at);
    let liabilities = read_all::<NtLiability>(input, &mut at, header.liability_count as usize);
    let tail = input.len() - needed;
    if !tail.is_multiple_of(size_of::<f64>()) {
        return Err(AbiError::LengthMismatch {
            expected: needed + tail.next_multiple_of(size_of::<f64>()),
            actual: input.len(),
        });
    }
    let indicators = read_all::<f64>(input, &mut at, tail / size_of::<f64>());
    Ok(StepRequest {
        candles,
        holdings,
        orders,
        account: Some(account),
        liabilities,
        indicators,
    })
}

/// Writes a reply into `out`, which must be at least [`reply_len`] bytes and 8-aligned.
///
/// `actions` must be in the order the algorithm emitted them: a batch is worked in sequence, so a
/// cancel emitted before its replacement is what releases the collateral the replacement freezes.
/// `indicators` must be in the order `Setup` reported its series names.
pub fn encode_reply(actions: &[NtAction], indicators: &[f64], out: &mut [u8]) -> Result<usize, AbiError> {
    let header = StepReplyHeader {
        action_count: actions.len() as u32,
        indicator_count: indicators.len() as u32,
        _pad: 0,
    };
    let needed = header.encoded_len();
    check(out, needed)?;

    let mut at = write_one(out, 0, &header);
    at = write_all(out, at, actions);
    at = write_all(out, at, indicators);
    Ok(at)
}

/// Reads a reply back, borrowing the arrays in place.
pub fn decode_reply(input: &[u8]) -> Result<(&[NtAction], &[f64]), AbiError> {
    check(input, size_of::<StepReplyHeader>())?;
    let header: StepReplyHeader = read_one(input, 0);
    let needed = header.encoded_len();
    if input.len() < needed {
        return Err(AbiError::LengthMismatch {
            expected: needed,
            actual: input.len(),
        });
    }

    let mut at = size_of::<StepReplyHeader>();
    let actions = read_all::<NtAction>(input, &mut at, header.action_count as usize);
    let indicators = read_all::<f64>(input, &mut at, header.indicator_count as usize);
    Ok((actions, indicators))
}

fn check(buffer: &[u8], needed: usize) -> Result<(), AbiError> {
    if !(buffer.as_ptr() as usize).is_multiple_of(BUFFER_ALIGN) {
        return Err(AbiError::Misaligned);
    }
    if buffer.len() < needed {
        return Err(AbiError::LengthMismatch {
            expected: needed,
            actual: buffer.len(),
        });
    }
    Ok(())
}

fn write_one<T: Copy>(out: &mut [u8], at: usize, value: &T) -> usize {
    // SAFETY: `check` has confirmed the buffer is 8-aligned and long enough, every record is a
    // multiple of 8 bytes so `at` is aligned too, and `T` is a `#[repr(C)]` record with no
    // uninitialized padding.
    unsafe { std::ptr::write(out.as_mut_ptr().add(at) as *mut T, *value) };
    at + size_of::<T>()
}

fn write_all<T: Copy>(out: &mut [u8], at: usize, values: &[T]) -> usize {
    // SAFETY: as `write_one`. The regions cannot overlap: `values` is the caller's own storage and
    // `out` is the buffer being filled.
    unsafe { std::ptr::copy_nonoverlapping(values.as_ptr(), out.as_mut_ptr().add(at) as *mut T, values.len()) };
    at + std::mem::size_of_val(values)
}

fn read_one<T: Copy>(input: &[u8], at: usize) -> T {
    // SAFETY: as `write_one`, on a buffer `check` has already validated.
    unsafe { std::ptr::read(input.as_ptr().add(at) as *const T) }
}

fn read_ref<'a, T>(input: &'a [u8], at: &mut usize) -> &'a T {
    // SAFETY: as `read_all`, for a single record.
    let value = unsafe { &*(input.as_ptr().add(*at) as *const T) };
    *at += size_of::<T>();
    value
}

fn read_all<'a, T>(input: &'a [u8], at: &mut usize, count: usize) -> &'a [T] {
    // SAFETY: as `write_one`. The length was validated against the header before this was called,
    // and the slice borrows `input` rather than outliving it.
    let slice = unsafe { std::slice::from_raw_parts(input.as_ptr().add(*at) as *const T, count) };
    *at += count * size_of::<T>();
    slice
}

/// A heap buffer that satisfies [`BUFFER_ALIGN`], for a host to reuse across every candle of a run.
///
/// `Vec<u8>` is aligned to 1 and cannot be asked for more, so a host that used one would be handing
/// the plugin a buffer it must refuse. This grows on demand and is never freed between calls, which
/// is what makes the `Step` path allocation-free after its first few candles.
pub struct AlignedBuffer {
    ptr: NonNull<u8>,
    capacity: usize,
}

// SAFETY: the buffer owns its allocation exclusively and hands out no interior references.
unsafe impl Send for AlignedBuffer {}
unsafe impl Sync for AlignedBuffer {}

impl AlignedBuffer {
    pub fn with_capacity(capacity: usize) -> Self {
        let capacity = capacity.max(BUFFER_ALIGN).next_multiple_of(BUFFER_ALIGN);
        let layout = Layout::from_size_align(capacity, BUFFER_ALIGN).expect("a buffer layout is always valid");
        // SAFETY: the layout has a non-zero size, since the capacity is floored at BUFFER_ALIGN.
        let ptr = unsafe { alloc_zeroed(layout) };
        let ptr = NonNull::new(ptr).unwrap_or_else(|| std::alloc::handle_alloc_error(layout));
        Self { ptr, capacity }
    }

    /// Makes room for at least `needed` bytes, reallocating if there is not already.
    ///
    /// The contents are not preserved: this is called before a call writes into the buffer, never
    /// between reading parts of one.
    pub fn reserve(&mut self, needed: usize) {
        if needed <= self.capacity {
            return;
        }
        *self = Self::with_capacity(needed.max(self.capacity * 2));
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn as_slice(&self) -> &[u8] {
        // SAFETY: the allocation is `capacity` bytes and was zeroed, so every byte is initialized.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.capacity) }
    }

    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        // SAFETY: as `as_slice`, and the borrow is exclusive.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.capacity) }
    }
}

impl Drop for AlignedBuffer {
    fn drop(&mut self) {
        let layout = Layout::from_size_align(self.capacity, BUFFER_ALIGN).expect("the layout this was allocated with");
        // SAFETY: the pointer came from `alloc_zeroed` with this exact layout and is freed once.
        unsafe { dealloc(self.ptr.as_ptr(), layout) };
    }
}
