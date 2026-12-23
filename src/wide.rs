// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! A whole number wider than any amount, for the operations that must be exact before they are rounded.
//!
//! An operation on two amounts is one on two whole numbers, once both have the same number of decimal places. Those numbers outgrow 128
//! bits: the widest here is the product of two amounts with 28 more places, which needs 286 bits. The SDKs of the other languages
//! compute the same operations the same way, on whole numbers, and that is what makes the three agree to the last digit.
//!
//! Nothing here is public. An author meets it as [`InstrumentRules`](crate::trading::InstrumentRules).

use std::cmp::Ordering;

const LIMBS: usize = 10;

/// A whole number from zero up, of at most 320 bits, the least significant word first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Wide([u32; LIMBS]);

impl Wide {
    pub(crate) const ZERO: Wide = Wide([0; LIMBS]);
    pub(crate) const ONE: Wide = Wide::from_u128(1);

    pub(crate) const fn from_u128(value: u128) -> Self {
        let mut limbs = [0; LIMBS];
        limbs[0] = value as u32;
        limbs[1] = (value >> 32) as u32;
        limbs[2] = (value >> 64) as u32;
        limbs[3] = (value >> 96) as u32;
        Wide(limbs)
    }

    /// The number, where 128 bits hold it.
    pub(crate) fn to_u128(self) -> Option<u128> {
        if self.0[4..].iter().any(|limb| *limb != 0) {
            return None;
        }
        Some(u128::from(self.0[0]) | u128::from(self.0[1]) << 32 | u128::from(self.0[2]) << 64 | u128::from(self.0[3]) << 96)
    }

    pub(crate) fn is_zero(self) -> bool {
        self.0.iter().all(|limb| *limb == 0)
    }

    /// The sum, or `None` where it is wider than this type.
    pub(crate) fn plus(self, other: Wide) -> Option<Wide> {
        let mut limbs = [0; LIMBS];
        let mut carry = 0u64;
        for (index, limb) in limbs.iter_mut().enumerate() {
            let sum = u64::from(self.0[index]) + u64::from(other.0[index]) + carry;
            *limb = sum as u32;
            carry = sum >> 32;
        }
        (carry == 0).then_some(Wide(limbs))
    }

    /// The difference. `other` is not greater than this number.
    fn minus(self, other: Wide) -> Wide {
        let mut limbs = [0; LIMBS];
        let mut borrow = 0i64;
        for (index, limb) in limbs.iter_mut().enumerate() {
            let difference = i64::from(self.0[index]) - i64::from(other.0[index]) - borrow;
            *limb = difference as u32;
            borrow = i64::from(difference < 0);
        }
        Wide(limbs)
    }

    /// The product, or `None` where it is wider than this type.
    pub(crate) fn times(self, other: Wide) -> Option<Wide> {
        let mut limbs = [0u32; LIMBS];
        for (low, left) in self.0.iter().enumerate() {
            if *left == 0 {
                continue;
            }
            let mut carry = 0u64;
            for (high, right) in other.0.iter().enumerate() {
                let Some(limb) = limbs.get_mut(low + high) else {
                    if *right != 0 || carry != 0 {
                        return None;
                    }
                    continue;
                };
                let sum = u64::from(*left) * u64::from(*right) + u64::from(*limb) + carry;
                *limb = sum as u32;
                carry = sum >> 32;
            }
            if carry != 0 {
                return None;
            }
        }
        Some(Wide(limbs))
    }

    /// The number with `power` zeros behind it, or `None` where that is wider than this type.
    pub(crate) fn times_power_of_ten(self, power: u32) -> Option<Wide> {
        let mut result = self;
        let mut left = power;
        while left > 0 {
            // Nine zeros at a time, which is what one word holds.
            let step = left.min(9);
            result = result.times(Wide::from_u128(10u128.pow(step)))?;
            left -= step;
        }
        Some(result)
    }

    /// The quotient and the rest of a division by ten.
    pub(crate) fn tenth(self) -> (Wide, u32) {
        let mut limbs = [0; LIMBS];
        let mut rest = 0u64;
        for index in (0..LIMBS).rev() {
            let value = rest << 32 | u64::from(self.0[index]);
            limbs[index] = (value / 10) as u32;
            rest = value % 10;
        }
        (Wide(limbs), rest as u32)
    }

    /// The quotient and the rest. `divisor` is not zero.
    pub(crate) fn divided_by(self, divisor: Wide) -> (Wide, Wide) {
        // Every price and quantity of a venue stays within 128 bits here, and the machine divides those.
        if let (Some(left), Some(right)) = (self.to_u128(), divisor.to_u128()) {
            return (Wide::from_u128(left / right), Wide::from_u128(left % right));
        }
        let mut quotient = Wide::ZERO;
        let mut rest = Wide::ZERO;
        for bit in (0..self.bits()).rev() {
            rest = rest.doubled();
            rest.0[0] |= self.0[bit / 32] >> (bit % 32) & 1;
            if rest >= divisor {
                rest = rest.minus(divisor);
                quotient.0[bit / 32] |= 1 << (bit % 32);
            }
        }
        (quotient, rest)
    }

    /// How many bits the number has, without the zeros in front.
    fn bits(self) -> usize {
        self.0
            .iter()
            .rposition(|limb| *limb != 0)
            .map_or(0, |index| index * 32 + (32 - self.0[index].leading_zeros() as usize))
    }

    /// Twice the number. The rest of a division is below its divisor, so its double fits wherever the divisor does twice. No divisor
    /// here has more than 286 bits.
    fn doubled(self) -> Wide {
        let mut limbs = [0; LIMBS];
        let mut carry = 0;
        for (index, limb) in limbs.iter_mut().enumerate() {
            *limb = self.0[index] << 1 | carry;
            carry = self.0[index] >> 31;
        }
        Wide(limbs)
    }
}

impl Ord for Wide {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.iter().rev().cmp(other.0.iter().rev())
    }
}

impl PartialOrd for Wide {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(text: &str) -> Wide {
        text.bytes().fold(Wide::ZERO, |value, digit| {
            value
                .times_power_of_ten(1)
                .unwrap()
                .plus(Wide::from_u128(u128::from(digit - b'0')))
                .unwrap()
        })
    }

    fn text(mut value: Wide) -> String {
        let mut digits = Vec::new();
        loop {
            let (quotient, rest) = value.tenth();
            digits.push(b'0' + rest as u8);
            value = quotient;
            if value.is_zero() {
                break;
            }
        }
        digits.reverse();
        String::from_utf8(digits).unwrap()
    }

    #[test]
    fn a_number_past_128_bits_multiplies_and_divides_exactly() {
        let largest = Wide::from_u128((1 << 96) - 1);
        let square = largest.times(largest).unwrap();
        assert_eq!(text(square), "6277101735386680763835789423049210091073826769276946612225");
        assert_eq!(square.to_u128(), None);
        assert_eq!(square.divided_by(largest), (largest, Wide::ZERO));

        let shifted = square.times_power_of_ten(28).unwrap();
        assert_eq!(text(shifted), format!("{}{}", text(square), "0".repeat(28)));
        let divisor = wide("123456789012345678901234567890123456789012345");
        let (quotient, rest) = shifted.divided_by(divisor);
        assert!(rest < divisor);
        assert_eq!(quotient.times(divisor).unwrap().plus(rest).unwrap(), shifted);
        assert_eq!(text(quotient), "508445245142328348609254801424134816009908");
    }

    #[test]
    fn a_result_wider_than_the_type_is_refused() {
        let wide = Wide::from_u128(u128::MAX);
        let square = wide.times(wide).unwrap();
        assert_eq!(square.times(wide), None, "384 bits");
        assert_eq!(Wide([u32::MAX; LIMBS]).plus(Wide::ONE), None);
        assert_eq!(Wide::ONE.times_power_of_ten(96).map(text), Some(format!("1{}", "0".repeat(96))));
        assert_eq!(Wide::ONE.times_power_of_ten(97), None);
    }

    #[test]
    fn numbers_are_ordered_by_value_and_ten_divides_them() {
        assert!(wide("100000000000000000000000000000000000000000") > wide("99999999999999999999999999999999999999999"));
        assert!(Wide::ZERO < Wide::ONE);
        assert_eq!(wide("12345678901234567890123456789012345678901234567890").tenth().1, 0);
        assert_eq!(wide("1234567890123456789012345678901234567890123456789").tenth().1, 9);
        assert_eq!(text(Wide::ZERO), "0");
    }
}
