// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The exact number an amount is held in: a price, a quantity, a balance, a fee.
//!
//! Most decimal fractions have no exact binary form, so a rule that floors or compares them as `f64` can decide wrongly at a boundary:
//! `0.00029 / 0.00001` is `28.999999999999996` and floors to 28 steps where the account holds 29, and a stop computed as
//! `50599.99999999999` is not reached by a close of exactly 50,600. A [`Decimal`] is a whole number with a count of decimal places beside
//! it, so `0.00029` is 29 and five places, and the floor is 29.
//!
//! # What is a decimal, and what stays an `f64`
//!
//! A number is a [`Decimal`] when it is an amount of an instrument or of money **and** a decision is taken from it: the prices of a
//! candle, a balance, the quantity and the prices of an order, a fill, a fee, what an account owes. A number that is a statistic stays
//! an `f64`: an indicator, a return, an average price, a volume, a leverage level. The two do not mix in arithmetic, and that is on
//! purpose. The compiler stops `close * 0.5` where `close` is exact, because the product would no longer be.
//!
//! # Arithmetic
//!
//! Addition, subtraction, multiplication and comparison are exact. **Division is the one operation that is not**: its result carries up
//! to 28 digits and lies on no grid, so the result of a division becomes a price or a quantity only through an operation that names the
//! direction of rounding ([`InstrumentRules`](crate::trading::InstrumentRules), [`Decimal::round_to`], [`Decimal::to_multiple`]).
//!
//! The whole number has 96 bits and the scale goes to 28 places, which is `rust_decimal`'s representation. The operators panic where a
//! result does not fit, as the operators of the integer types do in a debug build, and the `checked_` methods answer `None` instead. A
//! product of two amounts with more than 28 places between them is rounded to 28, which no amount of a venue reaches.
//!
//! # The two conversions with `f64`
//!
//! They are defined once, and every SDK implements exactly these.
//!
//! * [`Decimal::to_f64`] gives the nearest `f64`.
//! * [`Decimal::from_f64`] gives the shortest decimal that reads back as the same `f64`, which is the form Rust prints an `f64` in. A value that is
//!   not finite has no decimal.
//!
//! The pair is one-to-one for every decimal of up to 15 significant digits. The count of places is not kept: `50600.00` comes back as
//! `50600`, which is the same value.
//!
//! `rust_decimal`'s own `from_f64` is not the second conversion. It rounds to about 15 digits, so it turns `50599.99999999999` into
//! `50600` and says nothing. That is why this type owns its name here and does not hand out the other one.

use std::fmt;
use std::iter::Sum;
use std::ops::{Add, AddAssign, Div, DivAssign, Mul, MulAssign, Neg, Rem, Sub, SubAssign};
use std::str::FromStr;

use rust_decimal::RoundingStrategy;
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::wide::Wide;

/// An exact decimal number: a whole number of up to 96 bits, a scale of 0 to 28 places, and a sign.
///
/// Two decimals of the same value are equal whatever their scales are: `1.50 == 1.5`, and they hash alike. The scale is kept through
/// addition and multiplication, as a venue's text has it, and [`normalize`](Self::normalize) drops the trailing zeros.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Decimal(rust_decimal::Decimal);

/// The direction a value is moved in when it is put on a grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rounding {
    /// The largest value on the grid that is not above the value.
    Down,
    /// The smallest value on the grid that is not below the value.
    Up,
    /// The value on the grid that is nearest. A value exactly between two goes away from zero.
    Nearest,
}

impl Rounding {
    fn strategy(self) -> RoundingStrategy {
        match self {
            Rounding::Down => RoundingStrategy::ToNegativeInfinity,
            Rounding::Up => RoundingStrategy::ToPositiveInfinity,
            Rounding::Nearest => RoundingStrategy::MidpointAwayFromZero,
        }
    }
}

/// Text that is not a decimal number: not a number at all, or one with more than 28 places or more than 96 bits.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is not a decimal number")]
pub struct ParseDecimalError(pub String);

/// The powers of ten an `f64` holds exactly.
const POWERS_OF_TEN: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
];

/// Below this every whole number is an `f64`.
const EXACT_IN_F64: u128 = 1 << 53;

/// Below this a whole number has at most 15 digits.
const FIFTEEN_DIGITS: f64 = 1e15;

/// How many places the quick path of [`Decimal::from_f64`] tries before it leaves the value to the printed form.
const QUICK_PLACES: usize = 12;

impl Decimal {
    pub const ZERO: Decimal = Decimal(rust_decimal::Decimal::ZERO);
    pub const ONE: Decimal = Decimal(rust_decimal::Decimal::ONE);

    /// The largest scale a decimal has.
    pub const MAX_SCALE: u32 = 28;

    /// `mantissa / 10^scale`: `Decimal::new(5060000, 2)` is `50600.00`.
    ///
    /// # Panics
    ///
    /// Where `scale` is above [`MAX_SCALE`](Self::MAX_SCALE). [`try_new`](Self::try_new) answers `None` there.
    pub fn new(mantissa: i64, scale: u32) -> Self {
        Self::try_new(mantissa, scale).expect("the scale of a decimal is at most 28")
    }

    /// `mantissa / 10^scale`, or `None` where `scale` is above [`MAX_SCALE`](Self::MAX_SCALE).
    pub fn try_new(mantissa: i64, scale: u32) -> Option<Self> {
        rust_decimal::Decimal::try_new(mantissa, scale).ok().map(Self)
    }

    /// The shortest decimal that reads back as the same `f64`, or `None` where there is none: a value that is not finite, one beyond 96
    /// bits, or one whose shortest form has more than 28 places.
    ///
    /// This is the form Rust prints an `f64` in, so `0.1` is the decimal `0.1` and not the binary expansion `0.1000000000000000055…`. A
    /// decimal of up to 15 significant digits that was turned into an `f64` comes back as itself.
    pub fn from_f64(value: f64) -> Option<Self> {
        if !value.is_finite() {
            return None;
        }
        if value == 0.0 {
            return Some(Self::ZERO);
        }
        if let Some(quick) = Self::quick_from_f64(value) {
            return Some(quick);
        }
        let mut text = Text::<64>::new();
        fmt::Write::write_fmt(&mut text, format_args!("{value}")).ok()?;
        rust_decimal::Decimal::from_str_exact(text.as_str()).ok().map(Self::clean)
    }

    /// The same answer without printing, for a value that has at most 15 significant digits and few places, which is every price and
    /// quantity a venue publishes.
    ///
    /// The whole number `m` and the power `10^k` are both exact in an `f64`, so `m / 10^k` is the nearest `f64` of the decimal `m` with `k`
    /// places. Where that equals the value, the decimal reads back as the value. No two decimals of 15 digits share an `f64`, so it is the
    /// only one of that length, and a shorter one would be found at a smaller `k` first.
    fn quick_from_f64(value: f64) -> Option<Self> {
        let magnitude = value.abs();
        for (places, power) in POWERS_OF_TEN.iter().enumerate().take(QUICK_PLACES + 1) {
            let scaled = magnitude * power;
            if scaled >= FIFTEEN_DIGITS {
                return None;
            }
            let whole = scaled.round();
            if whole / power == magnitude {
                let mut mantissa = whole as i64;
                let mut scale = places as u32;
                while scale > 0 && mantissa % 10 == 0 {
                    mantissa /= 10;
                    scale -= 1;
                }
                return Self::try_new(if value < 0.0 { -mantissa } else { mantissa }, scale);
            }
        }
        None
    }

    /// The nearest `f64`.
    pub fn to_f64(self) -> f64 {
        let mantissa = self.0.mantissa();
        let scale = self.0.scale() as usize;
        let magnitude = mantissa.unsigned_abs();
        // Both operands are exact, so the division is rounded once, to the nearest.
        if magnitude < EXACT_IN_F64 && scale < POWERS_OF_TEN.len() {
            let value = magnitude as f64 / POWERS_OF_TEN[scale];
            return if mantissa < 0 { -value } else { value };
        }
        // Anything longer goes through its text, which the standard library reads to the nearest `f64`.
        let mut text = Text::<40>::new();
        let written = fmt::Write::write_fmt(&mut text, format_args!("{}", self.0));
        debug_assert!(written.is_ok(), "a decimal prints in at most 31 characters");
        text.as_str().parse().unwrap_or(f64::NAN)
    }

    /// How many places the decimal carries. `50600.00` has two, and equals `50600`, which has none.
    pub fn scale(self) -> u32 {
        self.0.scale()
    }

    /// The whole number: the value times `10^scale`.
    pub fn mantissa(self) -> i128 {
        self.0.mantissa()
    }

    pub fn is_zero(self) -> bool {
        self.0.is_zero()
    }

    /// Whether the value is above zero.
    pub fn is_positive(self) -> bool {
        !self.0.is_zero() && self.0.is_sign_positive()
    }

    /// Whether the value is below zero.
    pub fn is_negative(self) -> bool {
        !self.0.is_zero() && self.0.is_sign_negative()
    }

    pub fn abs(self) -> Self {
        Self(self.0.abs())
    }

    /// The same value without trailing zeros: `50600.00` becomes `50600`.
    pub fn normalize(self) -> Self {
        Self::clean(self.0.normalize())
    }

    /// The sum, or `None` where it does not fit.
    pub fn checked_add(self, other: Self) -> Option<Self> {
        self.0.checked_add(other.0).map(Self::clean)
    }

    /// The difference, or `None` where it does not fit.
    pub fn checked_sub(self, other: Self) -> Option<Self> {
        self.0.checked_sub(other.0).map(Self::clean)
    }

    /// The product, or `None` where it does not fit.
    pub fn checked_mul(self, other: Self) -> Option<Self> {
        self.0.checked_mul(other.0).map(Self::clean)
    }

    /// The quotient to 28 digits, or `None` where the divisor is zero or the result does not fit. The result lies on no grid.
    pub fn checked_div(self, other: Self) -> Option<Self> {
        self.0.checked_div(other.0).map(Self::clean)
    }

    /// The exact remainder, with the sign of `self`, or `None` where the divisor is zero.
    pub fn checked_rem(self, other: Self) -> Option<Self> {
        self.0.checked_rem(other.0).map(Self::clean)
    }

    /// The value at `places` decimal places, moved in the direction given.
    pub fn round_to(self, places: u32, rounding: Rounding) -> Self {
        Self::clean(self.0.round_dp_with_strategy(places, rounding.strategy()))
    }

    /// The multiple of `step` in the direction given: the largest that is not above the value, the smallest that is not below it, or the
    /// nearest. `None` where `step` is not above zero, or the result does not fit.
    ///
    /// It is found from the exact remainder and never from a quotient, since a quotient is rounded to 28 digits and can land on a whole
    /// number it did not reach. The result carries no trailing zeros.
    pub fn to_multiple(self, step: Self, rounding: Rounding) -> Option<Self> {
        if !step.is_positive() {
            return None;
        }
        let remainder = self.checked_rem(step)?;
        if remainder.is_zero() {
            return Some(self.normalize());
        }
        let toward_zero = self.checked_sub(remainder)?;
        let away_from_zero = if self.is_negative() {
            toward_zero.checked_sub(step)?
        } else {
            toward_zero.checked_add(step)?
        };
        let (below, above) = if self.is_negative() {
            (away_from_zero, toward_zero)
        } else {
            (toward_zero, away_from_zero)
        };
        let chosen = match rounding {
            Rounding::Down => below,
            Rounding::Up => above,
            // The remainder is under one step, so twice it fits wherever the step does twice. A step that large is no venue's.
            Rounding::Nearest if remainder.abs().checked_add(remainder.abs())? >= step => away_from_zero,
            Rounding::Nearest => toward_zero,
        };
        Some(chosen.normalize())
    }

    /// Whether the value is a whole number of `step`s. Nothing is a multiple of a step that is not above zero.
    pub fn is_multiple_of(self, step: Self) -> bool {
        step.is_positive() && self.checked_rem(step).is_some_and(Self::is_zero)
    }

    /// The decimal of a 96-bit whole number in three words, a sign and a scale, or `None` where the scale is above
    /// [`MAX_SCALE`](Self::MAX_SCALE). This is how a record of the plugin boundary is read.
    pub(crate) fn from_parts(lo: u32, mid: u32, hi: u32, negative: bool, scale: u32) -> Option<Self> {
        (scale <= Self::MAX_SCALE).then(|| Self::clean(rust_decimal::Decimal::from_parts(lo, mid, hi, negative, scale)))
    }

    /// The whole number without its sign: the value times `10^scale`, from zero up.
    pub(crate) fn whole(self) -> Wide {
        Wide::from_u128(self.0.mantissa().unsigned_abs())
    }

    /// `whole / 10^scale` with the sign given, or `None` where no decimal has that value.
    ///
    /// The places are kept where they fit. Zeros at the end are dropped only as far as they have to be, for a scale above
    /// [`MAX_SCALE`](Self::MAX_SCALE) or a whole number beyond 96 bits, and a digit that is not zero is never dropped.
    pub(crate) fn from_whole(mut whole: Wide, mut scale: u32, negative: bool) -> Option<Self> {
        const LARGEST: u128 = (1 << 96) - 1;
        loop {
            let fits = whole.to_u128().filter(|value| *value <= LARGEST);
            if let Some(value) = fits
                && scale <= Self::MAX_SCALE
            {
                return Some(Self::clean(rust_decimal::Decimal::from_parts(
                    value as u32,
                    (value >> 32) as u32,
                    (value >> 64) as u32,
                    negative,
                    scale,
                )));
            }
            if scale == 0 {
                return None;
            }
            let (tenth, rest) = whole.tenth();
            if rest != 0 {
                return None;
            }
            whole = tenth;
            scale -= 1;
        }
    }

    /// A zero has no sign here, so that it prints as `0` and has one form at the plugin boundary.
    fn clean(mut value: rust_decimal::Decimal) -> Self {
        if value.is_zero() {
            value.set_sign_positive(true);
        }
        Self(value)
    }
}

/// A value an operation takes as an amount: a [`Decimal`] as it is, or an `f64` through [`Decimal::from_f64`].
///
/// It exists for the operations that put a computed level on a grid, which take the result of an indicator as readily as an exact price.
/// `None` is an `f64` that has no decimal.
pub trait ToDecimal {
    fn to_decimal(self) -> Option<Decimal>;
}

impl ToDecimal for Decimal {
    fn to_decimal(self) -> Option<Decimal> {
        Some(self)
    }
}

impl ToDecimal for f64 {
    fn to_decimal(self) -> Option<Decimal> {
        Decimal::from_f64(self)
    }
}

/// A buffer on the stack to print into, since both conversions run per value on paths that must not allocate.
struct Text<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Text<N> {
    fn new() -> Self {
        Self { bytes: [0; N], len: 0 }
    }

    fn as_str(&self) -> &str {
        // Only whole `str`s are ever copied in.
        std::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

impl<const N: usize> fmt::Write for Text<N> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        if end > N {
            return Err(fmt::Error);
        }
        self.bytes[self.len..end].copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

impl fmt::Display for Decimal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}

impl fmt::Debug for Decimal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}

impl FromStr for Decimal {
    type Err = ParseDecimalError;

    /// A decimal in plain notation, exactly as written: `"0.00001000"` keeps its eight places. Text with more than 28 places is refused
    /// and not rounded.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        rust_decimal::Decimal::from_str_exact(text.trim())
            .map(Self::clean)
            .map_err(|_| ParseDecimalError(text.to_owned()))
    }
}

impl From<rust_decimal::Decimal> for Decimal {
    fn from(value: rust_decimal::Decimal) -> Self {
        Self::clean(value)
    }
}

impl From<Decimal> for rust_decimal::Decimal {
    fn from(value: Decimal) -> Self {
        value.0
    }
}

macro_rules! from_whole {
    ($($integer:ty),*) => {$(
        impl From<$integer> for Decimal {
            fn from(value: $integer) -> Self {
                Self(rust_decimal::Decimal::from(value))
            }
        }
    )*};
}

from_whole!(i8, i16, i32, i64, u8, u16, u32, u64);

macro_rules! operator {
    ($operator:ident, $method:ident, $assign:ident, $assign_method:ident, $checked:ident, $what:literal) => {
        impl $operator for Decimal {
            type Output = Decimal;

            fn $method(self, other: Decimal) -> Decimal {
                self.$checked(other).expect($what)
            }
        }

        impl $assign for Decimal {
            fn $assign_method(&mut self, other: Decimal) {
                *self = self.$checked(other).expect($what);
            }
        }
    };
}

operator!(
    Add,
    add,
    AddAssign,
    add_assign,
    checked_add,
    "the sum of two decimals does not fit in 96 bits"
);
operator!(
    Sub,
    sub,
    SubAssign,
    sub_assign,
    checked_sub,
    "the difference of two decimals does not fit in 96 bits"
);
operator!(
    Mul,
    mul,
    MulAssign,
    mul_assign,
    checked_mul,
    "the product of two decimals does not fit in 96 bits"
);
operator!(
    Div,
    div,
    DivAssign,
    div_assign,
    checked_div,
    "a decimal was divided by zero, or the quotient does not fit in 96 bits"
);

impl Rem for Decimal {
    type Output = Decimal;

    fn rem(self, other: Decimal) -> Decimal {
        self.checked_rem(other).expect("the remainder of a division by zero")
    }
}

impl Neg for Decimal {
    type Output = Decimal;

    fn neg(self) -> Decimal {
        Self::clean(-self.0)
    }
}

impl Sum for Decimal {
    fn sum<I: Iterator<Item = Decimal>>(iter: I) -> Decimal {
        iter.fold(Decimal::ZERO, Add::add)
    }
}

impl<'a> Sum<&'a Decimal> for Decimal {
    fn sum<I: Iterator<Item = &'a Decimal>>(iter: I) -> Decimal {
        iter.fold(Decimal::ZERO, |total, value| total + *value)
    }
}

/// As text, which is the one form that is exact in every reader of JSON.
impl Serialize for Decimal {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

/// From text, or from a number. A whole number is exact, and a number with a fraction is read as [`Decimal::from_f64`] reads it, which is
/// the decimal the document spelt wherever that had at most 15 significant digits. A number is accepted because an algorithm's parameters
/// arrive as plain JSON numbers.
impl<'de> Deserialize<'de> for Decimal {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Reader;

        impl Visitor<'_> for Reader {
            type Value = Decimal;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a decimal number, as text or as a number")
            }

            fn visit_str<E: de::Error>(self, text: &str) -> Result<Decimal, E> {
                text.parse().map_err(E::custom)
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Decimal, E> {
                Ok(Decimal::from(value))
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Decimal, E> {
                Ok(Decimal::from(value))
            }

            fn visit_f64<E: de::Error>(self, value: f64) -> Result<Decimal, E> {
                Decimal::from_f64(value).ok_or_else(|| E::custom(format_args!("{value} has no decimal form")))
            }
        }

        deserializer.deserialize_any(Reader)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    /// The first case of the report that started this type: a balance of 0.00029 on a step of 0.00001 is 29 steps, where `f64` counts 28.
    #[test]
    fn a_balance_floors_to_the_steps_it_holds() {
        assert_eq!((0.00029_f64 / 0.00001).floor(), 28.0, "the fault being fixed");
        let step = d("0.00001");
        assert_eq!(d("0.00029").to_multiple(step, Rounding::Down), Some(d("0.00029")));
        assert_eq!(d("0.0001999999999").to_multiple(step, Rounding::Down), Some(d("0.00019")));
        assert_eq!(d("0.123456789").to_multiple(step, Rounding::Down).unwrap().to_string(), "0.12345");
        assert_eq!(d("0.000009").to_multiple(step, Rounding::Down), Some(Decimal::ZERO));
        assert_eq!(d("1").to_multiple(Decimal::ZERO, Rounding::Down), None, "no step, no grid");
    }

    /// The second case: a stop that `f64` computes as 50599.99999999999 is 50,600 on the tick grid, and a close of 50,600 reaches it.
    #[test]
    fn a_computed_level_lands_on_the_tick_it_was_meant_for() {
        let computed = 55_000.0 * (1.0 - 2.0 * (1.0 - 48_000.0 / 50_000.0));
        assert_eq!(computed, 50_599.999_999_999_99, "the fault being fixed");
        let level = Decimal::from_f64(computed).unwrap();
        assert_eq!(level.to_string(), "50599.99999999999", "the conversion repairs nothing by itself");
        let stop = level.to_multiple(d("0.01"), Rounding::Nearest).unwrap();
        assert_eq!(stop, d("50600"));
        assert!(d("50600.00") <= stop, "a close of exactly 50,600 reaches the stop");
    }

    #[test]
    fn the_shortest_decimal_of_an_f64_is_what_rust_prints() {
        for (value, text) in [
            (0.1, "0.1"),
            (0.123456789, "0.123456789"),
            (50_000.01, "50000.01"),
            (50_600.0, "50600"),
            (-0.00001, "-0.00001"),
            (0.30000000000000004, "0.30000000000000004"),
            (28.999999999999996, "28.999999999999996"),
            (1e15, "1000000000000000"),
            (123456789012345680.0, "123456789012345680"),
            (5e-9, "0.000000005"),
            (1.5e-20, "0.000000000000000000015"),
            (-0.0, "0"),
        ] {
            assert_eq!(Decimal::from_f64(value).unwrap().to_string(), text);
            assert_eq!(
                text,
                format!("{}", if value == 0.0 { 0.0 } else { value }),
                "the reference is the printed form"
            );
        }
        assert_eq!(Decimal::from_f64(f64::NAN), None);
        assert_eq!(Decimal::from_f64(f64::INFINITY), None);
        assert_eq!(Decimal::from_f64(1e30), None, "beyond 96 bits");
        assert_eq!(Decimal::from_f64(1.2345678901234567e-15), None, "more than 28 places");
    }

    /// A stream of numbers that needs no dependency and is the same on every run.
    fn stream(seed: u64) -> impl FnMut() -> u64 {
        let mut state = seed;
        move || {
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }
    }

    #[test]
    fn the_quick_path_agrees_with_the_printed_form() {
        let mut next = stream(7);
        for _ in 0..200_000 {
            let places = (next() % 13) as u32;
            let mantissa = (next() % 2_000_000_000_000_000) as i64 - 1_000_000_000_000_000;
            let value = Decimal::new(mantissa, places).to_f64();
            let printed: Decimal = format!("{value}").parse().unwrap();
            assert_eq!(Decimal::from_f64(value).unwrap().to_string(), printed.normalize().to_string(), "{value}");
        }
        // And arbitrary bit patterns, most of which the quick path must leave alone.
        for _ in 0..200_000 {
            let value = f64::from_bits(next());
            let printed = format!("{value}").parse::<Decimal>().ok().map(Decimal::normalize);
            assert_eq!(
                Decimal::from_f64(value).map(|decimal| decimal.to_string()),
                printed.map(|decimal| decimal.to_string()),
                "{value}"
            );
        }
    }

    #[test]
    fn a_decimal_of_fifteen_digits_survives_the_f64_and_comes_back() {
        let mut next = stream(11);
        for _ in 0..200_000 {
            let places = (next() % 9) as u32;
            let mantissa = (next() % 1_000_000_000_000_000) as i64;
            let decimal = Decimal::new(mantissa, places);
            assert_eq!(Decimal::from_f64(decimal.to_f64()), Some(decimal), "{decimal}");
        }
    }

    #[test]
    fn the_nearest_f64_is_what_the_standard_library_reads_from_the_text() {
        let mut next = stream(13);
        for _ in 0..200_000 {
            let places = (next() % 29) as u32;
            let mantissa = next() as i64 >> (next() % 40);
            let decimal = Decimal::new(mantissa, places);
            assert_eq!(decimal.to_f64(), decimal.to_string().parse::<f64>().unwrap(), "{decimal}");
        }
        let long = d("79228162514264337593543950335");
        assert_eq!(long.to_f64(), 79228162514264337593543950335.0);
        assert_eq!(d("0.0000000000000000000000000001").to_f64(), 1e-28);
        assert_eq!(d("50600.01").to_f64(), 50600.01);
    }

    #[test]
    fn equal_values_are_equal_whatever_their_scales() {
        use std::collections::HashSet;
        assert_eq!(d("1.50"), d("1.5"));
        assert_eq!(d("1.50").to_string(), "1.50", "the scale is kept as written");
        assert_eq!(d("1.50").normalize().to_string(), "1.5");
        assert!(d("50600.00") > d("50599.99999999999"));
        let set: HashSet<Decimal> = [d("1.50"), d("1.5"), d("1.500")].into_iter().collect();
        assert_eq!(set.len(), 1);
        assert_eq!((d("0") * d("-1")).to_string(), "0", "a zero has no sign");
        assert_eq!((-Decimal::ZERO).to_string(), "0");
    }

    #[test]
    fn arithmetic_is_exact_and_division_says_where_it_is_not() {
        assert_eq!(d("0.1") + d("0.2"), d("0.3"));
        assert_eq!(d("0.00029") * d("50600.00"), d("14.674"));
        assert_eq!(d("1") - d("0.9"), d("0.1"));
        assert_eq!((d("1") / d("3")).to_string(), "0.3333333333333333333333333333");
        assert_ne!(d("1") / d("3") * d("3"), d("1"), "a quotient is not exact");
        assert_eq!(d("1").checked_div(Decimal::ZERO), None);
        assert_eq!(d("79228162514264337593543950335").checked_add(Decimal::ONE), None);
        assert_eq!([d("0.1"), d("0.2"), d("0.3")].iter().sum::<Decimal>(), d("0.6"));
    }

    #[test]
    fn a_multiple_is_found_in_each_direction_and_on_both_sides_of_zero() {
        let tick = d("0.05");
        assert_eq!(d("1.02").to_multiple(tick, Rounding::Down), Some(d("1")));
        assert_eq!(d("1.02").to_multiple(tick, Rounding::Up), Some(d("1.05")));
        assert_eq!(d("1.02").to_multiple(tick, Rounding::Nearest), Some(d("1")));
        assert_eq!(
            d("1.025").to_multiple(tick, Rounding::Nearest),
            Some(d("1.05")),
            "a tie goes away from zero"
        );
        assert_eq!(d("1.03").to_multiple(tick, Rounding::Nearest), Some(d("1.05")));
        assert_eq!(d("-1.02").to_multiple(tick, Rounding::Down), Some(d("-1.05")));
        assert_eq!(d("-1.02").to_multiple(tick, Rounding::Up), Some(d("-1")));
        assert_eq!(d("-1.025").to_multiple(tick, Rounding::Nearest), Some(d("-1.05")));
        assert!(d("50000.01").is_multiple_of(d("0.01")));
        assert!(!d("50000.005").is_multiple_of(d("0.01")));
        assert!(!d("1").is_multiple_of(Decimal::ZERO));
        // A quotient of 28 digits would round this one up to 10,000 steps. The remainder does not.
        let nearly = d("69999.99999999999999999999999");
        assert_eq!(nearly.to_multiple(d("7"), Rounding::Down), Some(d("69993")));
    }

    #[test]
    fn rounding_to_places_goes_in_the_direction_named() {
        assert_eq!(d("0.123456789").round_to(8, Rounding::Up), d("0.12345679"));
        assert_eq!(d("0.123456781").round_to(8, Rounding::Up), d("0.12345679"));
        assert_eq!(d("0.123456789").round_to(8, Rounding::Down), d("0.12345678"));
        assert_eq!(d("0.125").round_to(2, Rounding::Nearest), d("0.13"));
        assert_eq!(d("-0.125").round_to(2, Rounding::Nearest), d("-0.13"));
        assert_eq!(d("0.12").round_to(8, Rounding::Up), d("0.12"));
    }

    #[test]
    fn text_is_read_exactly_or_refused() {
        assert_eq!(d("0.00001000").to_string(), "0.00001000");
        assert_eq!(d(" 42 "), Decimal::from(42));
        assert!("".parse::<Decimal>().is_err());
        assert!("not a price".parse::<Decimal>().is_err());
        assert!(
            "0.00000000000000000000000000001".parse::<Decimal>().is_err(),
            "29 places are not rounded to 28"
        );
        assert!("NaN".parse::<Decimal>().is_err());
    }

    #[test]
    fn json_carries_a_decimal_as_text_and_reads_a_number_too() {
        assert_eq!(serde_json::to_string(&d("50600.00")).unwrap(), "\"50600.00\"");
        assert_eq!(serde_json::from_str::<Decimal>("\"0.00001000\"").unwrap().to_string(), "0.00001000");
        assert_eq!(serde_json::from_str::<Decimal>("0.01").unwrap(), d("0.01"));
        assert_eq!(serde_json::from_str::<Decimal>("5").unwrap(), d("5"));
        assert_eq!(serde_json::from_str::<Decimal>("-5").unwrap(), d("-5"));
        assert!(serde_json::from_str::<Decimal>("\"five\"").is_err());
        assert!(serde_json::from_str::<Decimal>("null").is_err());
    }
}
