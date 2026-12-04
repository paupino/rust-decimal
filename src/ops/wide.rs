// Wide (192-bit mantissa) decimal arithmetic for maintaining precision
// in iterative operations like exponentiation by squaring.
//
// A standard Decimal has a 96-bit mantissa (~28.9 decimal digits).
// When multiplying two 96-bit values, the product can be up to 192 bits.
// The existing mul_impl immediately rescales this back to 96 bits, losing
// precision. In iterative multiplication (e.g. powu), this precision loss
// compounds at each step.
//
// DecWide keeps a 192-bit mantissa (~57.8 decimal digits) throughout the
// computation, only truncating to 96 bits at the very end.

use crate::Decimal;
use crate::constants::POWERS_10;

/// Maximum power of 10 that fits in a u32 (10^9 = 1,000,000,000).
/// Duplicated here so `wide.rs` compiles regardless of `legacy-ops`.
const MAX_I32_SCALE: i32 = 9;

/// Extended precision decimal with 192-bit mantissa.
/// Used as an intermediate representation to avoid precision loss in
/// iterative operations.
#[derive(Clone, Debug)]
pub(crate) struct DecWide {
    /// 192-bit mantissa stored as 6 × 32-bit words (little-endian)
    data: [u32; 6],
    scale: u32,
    negative: bool,
}

/// 384-bit buffer for intermediate multiplication results.
struct Buf48 {
    data: [u32; 12],
}

impl DecWide {
    #[inline]
    const fn is_zero(&self) -> bool {
        let mut i = 0;
        while i < 6 {
            if self.data[i] != 0 {
                return false;
            }
            i += 1;
        }
        true
    }

    #[inline]
    pub const fn from_decimal(d: &Decimal) -> Self {
        let m = d.mantissa_array3();
        DecWide {
            data: [m[0], m[1], m[2], 0, 0, 0],
            scale: d.scale(),
            negative: d.is_sign_negative(),
        }
    }

    pub fn to_decimal(&self) -> Option<Decimal> {
        let mut data = self.data;
        let mut scale = self.scale as i32;
        let mut upper = upper_word_6(&data);

        if upper <= 2 && scale <= Decimal::MAX_SCALE as i32 {
            return Some(Decimal::from_parts(
                data[0],
                data[1],
                data[2],
                self.negative,
                scale as u32,
            ));
        }

        rescale_buf::<6, 2>(&mut data, &mut upper, &mut scale)?;

        Some(Decimal::from_parts(
            data[0],
            data[1],
            data[2],
            self.negative,
            scale as u32,
        ))
    }

    /// Multiply two DecWide values, keeping 192-bit precision.
    pub fn checked_mul(&self, other: &DecWide) -> Option<DecWide> {
        if self.is_zero() || other.is_zero() {
            return Some(DecWide {
                data: [0; 6],
                scale: 0,
                negative: false,
            });
        }

        let scale = self.scale + other.scale;
        let negative = self.negative ^ other.negative;

        let mut product = Buf48 {
            data: mul_192(&self.data, &other.data),
        };

        let mut upper = product.upper_word();
        let mut scale = scale as i32;

        if upper <= 5 {
            let mut data = [0u32; 6];
            data.copy_from_slice(&product.data[..6]);

            let max_wide_scale = 57i32;
            if scale > max_wide_scale {
                let mut excess = scale - max_wide_scale;
                let mut u = upper_word_6(&data);
                while excess > 0 {
                    let power_idx = (excess).min(MAX_I32_SCALE) as usize;
                    div_buf_by_power(&mut data, &mut u, power_idx);
                    excess -= power_idx as i32;
                    scale -= power_idx as i32;
                }
            }

            return Some(DecWide {
                data,
                scale: scale as u32,
                negative,
            });
        }

        rescale_buf::<12, 5>(&mut product.data, &mut upper, &mut scale)?;

        let mut data = [0u32; 6];
        data.copy_from_slice(&product.data[..6]);
        Some(DecWide {
            data,
            scale: scale as u32,
            negative,
        })
    }

    /// Add two DecWide values, keeping 192-bit precision.
    pub fn checked_add(&self, other: &DecWide) -> Option<DecWide> {
        if self.is_zero() {
            return Some(other.clone());
        }
        if other.is_zero() {
            return Some(self.clone());
        }

        if self.negative != other.negative {
            // a + (-b) = a - b: flip other's sign and subtract
            return self.checked_sub_impl(other, !other.negative);
        }

        // Same sign: align scales, then add mantissas
        let (mut a, mut b) = (self.clone(), other.clone());
        align_scales(&mut a, &mut b)?;

        let mut carry = 0u64;
        let mut data = [0u32; 6];
        for (dest, (&a_word, &b_word)) in data.iter_mut().zip(a.data.iter().zip(b.data.iter())) {
            carry += a_word as u64 + b_word as u64;
            *dest = carry as u32;
            carry >>= 32;
        }

        if carry > 0 {
            // Overflow 192 bits - divide by 10 to make room
            let mut buf = [0u32; 7];
            buf[..6].copy_from_slice(&data);
            buf[6] = carry as u32;
            let mut scale = a.scale as i32;
            let mut remainder = 0u32;
            for i in (0..7).rev() {
                let num = (buf[i] as u64) + ((remainder as u64) << 32);
                buf[i] = (num / 10) as u32;
                remainder = (num % 10) as u32;
            }
            scale -= 1;
            if scale < 0 {
                return None;
            }
            data.copy_from_slice(&buf[..6]);
            if remainder >= 5 {
                add_one(&mut data);
            }
            return Some(DecWide {
                data,
                scale: scale as u32,
                negative: a.negative,
            });
        }

        Some(DecWide {
            data,
            scale: a.scale,
            negative: a.negative,
        })
    }

    /// Core subtraction with explicit sign for `other`.
    fn checked_sub_impl(&self, other: &DecWide, other_negative: bool) -> Option<DecWide> {
        if other.is_zero() {
            return Some(self.clone());
        }
        if self.is_zero() {
            return Some(DecWide {
                data: other.data,
                scale: other.scale,
                negative: !other_negative,
            });
        }

        if self.negative != other_negative {
            // Different effective signs: a - (-b) = a + b
            let mut b = other.clone();
            b.negative = self.negative; // same sign as self
            return self.checked_add(&b);
        }

        // Same effective sign: align and subtract
        let (mut a, mut b_val) = (self.clone(), other.clone());
        b_val.negative = other_negative;
        align_scales(&mut a, &mut b_val)?;

        let a_bigger = cmp_data(&a.data, &b_val.data) != core::cmp::Ordering::Less;
        let (big, small, neg) = if a_bigger {
            (&a.data, &b_val.data, a.negative)
        } else {
            (&b_val.data, &a.data, !a.negative)
        };

        let mut borrow = 0i64;
        let mut data = [0u32; 6];
        for i in 0..6 {
            let diff = big[i] as i64 - small[i] as i64 - borrow;
            if diff < 0 {
                data[i] = (diff + (1i64 << 32)) as u32;
                borrow = 1;
            } else {
                data[i] = diff as u32;
                borrow = 0;
            }
        }

        Some(DecWide {
            data,
            scale: a.scale,
            negative: neg,
        })
    }

    /// Divide by a small u32 value (for Taylor series: divide by i).
    pub fn checked_div_u32(&self, divisor: u32) -> Option<DecWide> {
        if divisor == 0 {
            return None;
        }
        if self.is_zero() || divisor == 1 {
            return Some(self.clone());
        }

        let mut data = self.data;
        let mut remainder = 0u64;

        for i in (0..6).rev() {
            let num = (data[i] as u64) + (remainder << 32);
            data[i] = (num / divisor as u64) as u32;
            remainder = num % divisor as u64;
        }

        let mut scale = self.scale;

        while remainder > 0 {
            let upper = upper_word_6(&data);
            let used_bits = if upper == 0 && data[0] == 0 {
                0
            } else {
                upper * 32 + (32 - data[upper].leading_zeros() as usize)
            };
            let free_digits = (((192 - used_bits as i32) * 77) >> 8).max(0) as u32;
            let extra_scale = free_digits.min(9);

            if extra_scale == 0 || scale + extra_scale > 57 {
                break;
            }

            let power = POWERS_10[extra_scale as usize];
            let mut carry = 0u64;
            for word in data.iter_mut() {
                carry += *word as u64 * power as u64;
                *word = carry as u32;
                carry >>= 32;
            }
            let rem_scaled = remainder * power as u64;
            let extra_quotient = rem_scaled / divisor as u64;
            remainder = rem_scaled % divisor as u64;
            let mut add_carry = extra_quotient;
            for word in data.iter_mut() {
                add_carry += *word as u64;
                *word = add_carry as u32;
                add_carry >>= 32;
                if add_carry == 0 {
                    break;
                }
            }
            scale += extra_scale;
        }

        // Round
        if remainder > 0 {
            let half = divisor as u64 / 2;
            if remainder > half || (remainder == half && (data[0] & 1) != 0) {
                add_one(&mut data);
            }
        }

        Some(DecWide {
            data,
            scale,
            negative: self.negative,
        })
    }

    /// Check if this value's magnitude is less than or equal to 1e-28.
    /// Uses a fast path that avoids the expensive to_decimal() rescale in most cases.
    #[inline]
    pub const fn magnitude_le_28(&self) -> bool {
        if self.is_zero() {
            return true;
        }
        // value = mantissa * 10^(-scale)
        // We want: mantissa * 10^(-scale) <= 10^(-28)
        // i.e.: mantissa <= 10^(scale - 28)
        //
        // Fast check: if the mantissa fits in one u32 word (< 4.3e9 < 10^10)
        // and scale >= 38, then value < 10^10 * 10^(-38) = 10^(-28). Done.
        //
        // If mantissa fits in two words (< 1.8e19 < 10^20)
        // and scale >= 48, then value < 10^20 * 10^(-48) = 10^(-28). Done.
        let upper = upper_word_6(&self.data);
        let min_scale = match upper {
            0 => 38,
            1 => 48,
            2 => 57,           // 10^29 < 2^97, so 3 words with scale >= 57 → value < 10^(-28)
            _ => return false, // Large mantissa, definitely > 1e-28
        };
        self.scale >= min_scale
    }

    /// Negate in place
    #[inline]
    pub fn negate(&mut self) {
        if !self.is_zero() {
            self.negative = !self.negative;
        }
    }

    pub const fn one() -> DecWide {
        DecWide::from_decimal(&Decimal::ONE)
    }

    /// Rounds the value half to even to at most `max_scale` decimal places.
    fn reduce_scale_to(&mut self, max_scale: u32) {
        let mut upper = upper_word_6(&self.data);
        while self.scale > max_scale {
            let step = (self.scale - max_scale).min(MAX_I32_SCALE as u32);
            div_buf_by_power(&mut self.data, &mut upper, step as usize);
            self.scale -= step;
        }
    }
}

#[inline]
fn add_one<const N: usize>(data: &mut [u32; N]) {
    let mut carry = 1u64;
    for word in data.iter_mut() {
        carry += *word as u64;
        *word = carry as u32;
        carry >>= 32;
        if carry == 0 {
            break;
        }
    }
}

fn align_scales(a: &mut DecWide, b: &mut DecWide) -> Option<()> {
    if a.scale == b.scale {
        return Some(());
    }

    let (smaller, larger_scale) = if a.scale < b.scale {
        (&mut *a, b.scale)
    } else {
        (&mut *b, a.scale)
    };

    let diff = larger_scale - smaller.scale;
    let mut remaining = diff;
    while remaining > 0 {
        let step = remaining.min(MAX_I32_SCALE as u32);
        let power = POWERS_10[step as usize];

        let mut carry = 0u64;
        for i in 0..6 {
            carry += smaller.data[i] as u64 * power as u64;
            smaller.data[i] = carry as u32;
            carry >>= 32;
        }

        if carry > 0 {
            return None;
        }

        smaller.scale += step;
        remaining -= step;
    }

    Some(())
}

const fn cmp_data(a: &[u32; 6], b: &[u32; 6]) -> core::cmp::Ordering {
    let mut i = 5;
    loop {
        if a[i] > b[i] {
            return core::cmp::Ordering::Greater;
        }
        if a[i] < b[i] {
            return core::cmp::Ordering::Less;
        }
        if i == 0 {
            return core::cmp::Ordering::Equal;
        }
        i -= 1;
    }
}

impl Buf48 {
    const fn upper_word(&self) -> usize {
        let mut i = 11;
        while i > 0 {
            if self.data[i] > 0 {
                return i;
            }
            i -= 1;
        }
        0
    }
}

/// The full 384 bit product of two 192 bit mantissas, as 32 bit words (little-endian).
///
/// The words are multiplied in pairs, as three 64 bit limbs with 128 bit products: 9 multiplications
/// instead of the 36 that 32 bit limbs need. Leading zero limbs are skipped.
fn mul_192(a: &[u32; 6], b: &[u32; 6]) -> [u32; 12] {
    let limbs = |words: &[u32; 6]| [0, 1, 2].map(|i| u64::from(words[2 * i]) | (u64::from(words[2 * i + 1]) << 32));
    let a = limbs(a);
    let b = limbs(b);
    let a_len = a.iter().rposition(|it| *it != 0).map_or(0, |it| it + 1);
    let b_len = b.iter().rposition(|it| *it != 0).map_or(0, |it| it + 1);

    let mut product = [0u64; 6];
    for (i, &a_limb) in a.iter().enumerate().take(a_len) {
        let mut carry = 0u64;
        for (j, &b_limb) in b.iter().enumerate().take(b_len) {
            // At most (2^64 - 1)^2 + 2 * (2^64 - 1) = 2^128 - 1, so this cannot overflow.
            let sum = u128::from(a_limb) * u128::from(b_limb) + u128::from(product[i + j]) + u128::from(carry);
            product[i + j] = sum as u64;
            carry = (sum >> 64) as u64;
        }
        // The rows before this one end below this limb, so it is still zero.
        product[i + b_len] = carry;
    }

    let mut words = [0u32; 12];
    for (i, limb) in product.iter().enumerate() {
        words[2 * i] = *limb as u32;
        words[2 * i + 1] = (*limb >> 32) as u32;
    }
    words
}

const fn upper_word_6(data: &[u32; 6]) -> usize {
    let mut i = 5;
    while i > 0 {
        if data[i] > 0 {
            return i;
        }
        i -= 1;
    }
    0
}

/// Divides the words up to `upper` by `DIVISOR`, and returns the remainder.
///
/// As the divisor is a constant, the compiler replaces the division by a multiplication, which
/// takes a fraction of the time of a division by a divisor that is only known at runtime.
#[inline(always)]
fn div_words_by<const N: usize, const DIVISOR: u32>(data: &mut [u32; N], upper: usize) -> u32 {
    let mut remainder = 0u32;
    for i in (0..=upper).rev() {
        let num = u64::from(data[i]) | (u64::from(remainder) << 32);
        data[i] = (num / u64::from(DIVISOR)) as u32;
        remainder = (num % u64::from(DIVISOR)) as u32;
    }
    remainder
}

/// Divides the words up to `upper` by `10^exponent`, and returns the remainder. `exponent` is at
/// most 9.
///
/// The rescaling of products divides by powers of 10 many times, so each of them is a constant
/// divisor of its own (see `div_words_by`).
fn div_words_by_power_of_10<const N: usize>(data: &mut [u32; N], upper: usize, exponent: usize) -> u32 {
    match exponent {
        // dividing by 1 leaves the words as they are, with no remainder
        0 => 0,
        1 => div_words_by::<N, 10>(data, upper),
        2 => div_words_by::<N, 100>(data, upper),
        3 => div_words_by::<N, 1_000>(data, upper),
        4 => div_words_by::<N, 10_000>(data, upper),
        5 => div_words_by::<N, 100_000>(data, upper),
        6 => div_words_by::<N, 1_000_000>(data, upper),
        7 => div_words_by::<N, 10_000_000>(data, upper),
        8 => div_words_by::<N, 100_000_000>(data, upper),
        9 => div_words_by::<N, 1_000_000_000>(data, upper),
        _ => unreachable!("exponents above 9 do not fit a u32 divisor"),
    }
}

fn div_buf_by_power<const N: usize>(data: &mut [u32; N], upper: &mut usize, exponent: usize) {
    let power = POWERS_10[exponent];
    let u = *upper;
    let remainder = div_words_by_power_of_10(data, u, exponent);

    if data[u] == 0 && u > 0 {
        *upper = u - 1;
    }

    let power_half = power >> 1;
    if remainder > power_half || (remainder == power_half && (data[0] & 1) != 0) {
        add_one(data);
    }
}

fn rescale_buf<const N: usize, const TARGET: usize>(
    data: &mut [u32; N],
    upper: &mut usize,
    scale: &mut i32,
) -> Option<()> {
    if *upper <= TARGET && *scale <= Decimal::MAX_SCALE as i32 {
        return Some(());
    }

    let mut rescale_target = if *upper > TARGET {
        // One bit less than the bits above the target words, as in `Buf24::rescale`, so that the
        // estimate is never more digits than have to be removed
        let bits = (*upper - TARGET) as i32 * 32 - (data[*upper].leading_zeros() as i32) - 1;
        (((bits.max(0)) * 77) >> 8) + 1
    } else {
        0i32
    };

    let max_scale = if TARGET <= 2 { Decimal::MAX_SCALE as i32 } else { 57 };
    if *scale - rescale_target > max_scale {
        rescale_target = *scale - max_scale;
    }

    if rescale_target <= 0 && *upper <= TARGET {
        return Some(());
    }
    if rescale_target > *scale {
        return None;
    }

    let mut sticky = 0u32;
    let mut remainder = 0u32;
    // half of the divisor of the last division
    let mut half = 0u32;

    while rescale_target > 0 || *upper > TARGET {
        sticky |= remainder;
        let power_idx = rescale_target.clamp(1, MAX_I32_SCALE) as usize;
        remainder = div_words_by_power_of_10(data, *upper, power_idx);

        while *upper > 0 && data[*upper] == 0 {
            *upper -= 1;
        }

        *scale -= power_idx as i32;
        rescale_target -= power_idx as i32;
        half = POWERS_10[power_idx] >> 1;

        if *upper > TARGET && rescale_target <= 0 {
            if *scale <= 0 {
                return None;
            }
            rescale_target = 1;
        }
    }

    // Round half to even: up if the remainder of the last division is more than half its divisor,
    // or exactly half and either the result is odd or an earlier division left a remainder
    if remainder > half || (remainder == half && ((data[0] & 1) | sticky) != 0) {
        let mut carry = true;
        for word in data.iter_mut() {
            if carry {
                *word = word.wrapping_add(1);
                carry = *word == 0;
            } else {
                break;
            }
        }
        if carry || data.get(TARGET + 1).is_some_and(|&w| w > 0) {
            if *scale <= 0 {
                return None;
            }
            let power = POWERS_10[1];
            let mut rem2 = 0u32;
            for i in (0..N).rev() {
                if data[i] > 0 {
                    *upper = i;
                    break;
                }
            }
            for i in (0..=*upper).rev() {
                let num = (data[i] as u64) + ((rem2 as u64) << 32);
                data[i] = (num / power as u64) as u32;
                rem2 = (num as u32).wrapping_sub(data[i].wrapping_mul(power));
            }
            while *upper > 0 && data[*upper] == 0 {
                *upper -= 1;
            }
            *scale -= 1;
            // Round this division too. The value divided is a power of two, so `rem2` is 6, and the
            // value before the round up was at most half a unit lower: more than half is left.
            if rem2 > 5 {
                add_one(data);
            }
        }
    }

    if *scale < 0 || *upper > TARGET {
        return None;
    }

    Some(())
}

/// Exponentiation by squaring using adaptive precision.
///
/// For small exponents (fewer than 10 squarings, i.e. exp < 1024), uses
/// standard 96-bit Decimal arithmetic - fast and sufficient precision (~18+
/// correct digits). For large exponents, uses 192-bit DecWide intermediates
/// to prevent precision loss from compounding over many squarings.
pub(crate) fn powu_wide(base: &Decimal, exp: u64) -> Option<Decimal> {
    if exp == 0 {
        return Some(Decimal::ONE);
    }
    if base.is_zero() {
        return Some(Decimal::ZERO);
    }
    if *base == Decimal::ONE {
        return Some(Decimal::ONE);
    }

    match exp {
        1 => Some(*base),
        2 => base.checked_mul(*base),
        _ => {
            // Number of squarings = bit_length - 1.
            // Each squaring in 96-bit loses ~1 decimal digit.
            // With ≤10 squarings (exp < 1024), we keep 18+ correct digits.
            let squarings = 63 - exp.leading_zeros();
            if squarings < 10 {
                powu_narrow(base, exp)
            } else {
                powu_192(base, exp)
            }
        }
    }
}

/// Fast path: exponentiation by squaring using 96-bit Decimal.
fn powu_narrow(base: &Decimal, exp: u64) -> Option<Decimal> {
    let mut product = Decimal::ONE;
    let mut mask = exp;
    let mut power = *base;

    for n in 0..(64 - exp.leading_zeros()) {
        if n > 0 {
            power = power.checked_mul(power)?;
            mask >>= 1;
        }
        if mask & 0x01 > 0 {
            product = product.checked_mul(power)?;
        }
    }

    product.normalize_assign();
    Some(product)
}

/// Precise path: exponentiation by squaring using 192-bit DecWide.
fn powu_192(base: &Decimal, exp: u64) -> Option<Decimal> {
    let mut product = DecWide::from_decimal(&Decimal::ONE);
    let mut mask = exp;
    let mut power = DecWide::from_decimal(base);

    for n in 0..(64 - exp.leading_zeros()) {
        if n > 0 {
            power = power.checked_mul(&power)?;
            mask >>= 1;
        }
        if mask & 0x01 > 0 {
            product = product.checked_mul(&power)?;
        }
    }

    let mut result = product.to_decimal()?;
    result.normalize_assign();
    Some(result)
}

/// Compute exp(x) using 192-bit intermediate precision.
///
/// Uses argument reduction: exp(x) = exp(n) * exp(r) where n = floor(x), r = x - n.
/// - exp(n) = e^n via powu squaring in DecWide
/// - exp(r) via Taylor series entirely in DecWide
pub(crate) fn exp_wide(value: &Decimal) -> Option<Decimal> {
    if value.is_zero() {
        return Some(Decimal::ONE);
    }
    if value.is_sign_negative() {
        let mut pos = *value;
        pos.set_sign_positive(true);
        let exp = exp_wide(&pos)?;
        return Decimal::ONE.checked_div(exp);
    }

    let n = value.floor();
    let r = value.checked_sub(n)?;

    // Compute exp(r) via Taylor series in DecWide precision
    let r_wide = DecWide::from_decimal(&r);
    let exp_r = if r.is_zero() {
        DecWide::from_decimal(&Decimal::ONE)
    } else {
        let one_wide = DecWide::from_decimal(&Decimal::ONE);
        let mut result = one_wide.checked_add(&r_wide)?;
        let mut term = r_wide.clone();

        for i in 2..100u32 {
            term = r_wide.checked_mul(&term.checked_div_u32(i)?)?;
            result = result.checked_add(&term)?;

            if term.magnitude_le_28() {
                break;
            }
        }
        result
    };

    if n.is_zero() {
        return exp_r.to_decimal();
    }

    let m = n.mantissa_array3();
    if m[2] != 0 {
        return None;
    }
    let n_u64 = m[0] as u64 + ((m[1] as u64) << 32);

    // Compute e^n in DecWide via squaring.
    // We use the 28-digit Decimal::E (not the 57-digit WIDE_E) because when
    // squared, 28 digits → 56 digits which fits perfectly in DecWide's 192
    // bits (~57.8 digits) with minimal truncation. Starting with 57 digits
    // would overflow to 114 digits on first squaring, losing half immediately.
    let exp_n = {
        let mut product = DecWide::from_decimal(&Decimal::ONE);
        let mut mask = n_u64;
        let mut power = DecWide::from_decimal(&Decimal::E);

        for i in 0..(64 - n_u64.leading_zeros()) {
            if i > 0 {
                power = power.checked_mul(&power)?;
                mask >>= 1;
            }
            if mask & 0x01 > 0 {
                product = product.checked_mul(&power)?;
            }
        }
        product
    };

    let result_wide = exp_n.checked_mul(&exp_r)?;
    let mut result = result_wide.to_decimal()?;
    result.normalize_assign();
    Some(result)
}

// Scale of the wide sum in ln_wide: 55 decimal places keep |ln(x)| <= 67 for every Decimal within 192 bits.
const LN_SUM_SCALE: u32 = 55;

// ln(10) = 2.3025850929940456840179914546843642076011014886287729760 (scale 55)
const LN10_WIDE: DecWide = DecWide {
    data: [2321278048, 3264439495, 2839364617, 344571219, 2306652710, 15754926],
    scale: LN_SUM_SCALE,
    negative: false,
};

// ln(Decimal::E) = 1.0000000000000000000000000000174144938715158367538151213 (scale 55)
const LN_DECIMAL_E_WIDE: DecWide = DecWide {
    data: [61505325, 3251320787, 1921756551, 3003120218, 2825384195, 6842277],
    scale: LN_SUM_SCALE,
    negative: false,
};

// ln(Decimal::E_INVERSE) = -0.9999999999999999999999999998952397762933739670298624491 (scale 55)
const LN_DECIMAL_E_INVERSE_WIDE: DecWide = DecWide {
    data: [3600744939, 2776674583, 1855525504, 3003120218, 2825384195, 6842277],
    scale: LN_SUM_SCALE,
    negative: true,
};

/// Compute ln(x) using 192-bit intermediate precision.
///
/// Uses range reduction (multiply/divide by e), then the atanh series:
/// ln(x) = 2 * atanh((x-1)/(x+1)) where atanh(z) = z + z³/3 + z⁵/5 + ...
/// This converges much faster than the standard ln(1+t) series.
pub(crate) fn ln_wide(value: &Decimal) -> Option<Decimal> {
    if value.is_sign_negative() || value.is_zero() {
        return None;
    }
    if *value == Decimal::ONE {
        return Some(Decimal::ZERO);
    }

    // Exact power-of-10 range reduction: write value = x * 10^k with x ∈ [1, 10).
    // This is exact for Decimal (just adjusting the scale), avoiding the compounding
    // rounding errors that occur when multiplying tiny values by E repeatedly.
    let mut x = *value;
    let mut k: i32 = 0;
    while x < Decimal::ONE {
        x *= Decimal::TEN;
        k -= 1;
    }
    while x >= Decimal::TEN {
        x /= Decimal::TEN;
        k += 1;
    }

    // e-based reduction to get x into (e^-1, 1] (at most ~3 steps from [1, 10)). The 28-digit
    // Decimal::E_INVERSE and Decimal::E are not exactly 1/e and e, so the steps are counted
    // separately and their exact logarithms are used in the sum below.
    let mut e_inverse_steps: i64 = 0;
    let mut e_steps: i64 = 0;
    if x != Decimal::ONE {
        while x >= Decimal::ONE {
            x *= Decimal::E_INVERSE;
            e_inverse_steps += 1;
        }
        while x <= Decimal::E_INVERSE {
            x *= Decimal::E;
            e_steps += 1;
        }
    }

    // ln(x) for x in (e^-1, 1]
    let mut ln_x = DecWide::from_decimal(&Decimal::ZERO);
    let x_wide = DecWide::from_decimal(&x);
    let one_wide = DecWide::one();
    let x_minus_1 = x_wide.checked_sub_impl(&one_wide, false)?;
    if !x_minus_1.is_zero() {
        let x_plus_1 = x_wide.checked_add(&one_wide)?;

        // z = (x-1)/(x+1): compute via wide division (multiply by reciprocal approximation)
        // Since we don't have wide division, convert to Decimal for this one division
        let x_m1_dec = x_minus_1.to_decimal()?;
        let x_p1_dec = x_plus_1.to_decimal()?;
        let z_dec = x_m1_dec.checked_div(x_p1_dec)?;

        let z = DecWide::from_decimal(&z_dec);
        let z2 = z.checked_mul(&z)?;

        // atanh(z) = z + z³/3 + z⁵/5 + z⁷/7 + ...
        let mut result = z.clone();
        let mut term = z;

        for n in 1..100u32 {
            let denom = 2 * n + 1;
            term = term.checked_mul(&z2)?;
            let contribution = term.checked_div_u32(denom)?;
            result = result.checked_add(&contribution)?;

            if contribution.magnitude_le_28() {
                break;
            }
        }

        // ln(x) = 2 * atanh(z)
        let two = DecWide::from_decimal(&Decimal::TWO);
        ln_x = two.checked_mul(&result)?;
        ln_x.reduce_scale_to(LN_SUM_SCALE);
    }

    // ln(value) = k*ln(10) - e_inverse_steps*ln(E_INVERSE) - e_steps*ln(E) + ln(x), summed in wide
    // precision with at most LN_SUM_SCALE decimal places, so aligning the scales can't overflow, and
    // rounded to a Decimal once.
    let mut sum = ln_x;
    for (multiplier, wide_ln) in [
        (k as i64, &LN10_WIDE),
        (-e_inverse_steps, &LN_DECIMAL_E_INVERSE_WIDE),
        (-e_steps, &LN_DECIMAL_E_WIDE),
    ] {
        if multiplier != 0 {
            let multiple = DecWide::from_decimal(&Decimal::new(multiplier, 0)).checked_mul(wide_ln)?;
            sum = sum.checked_add(&multiple)?;
        }
    }
    let mut out = sum.to_decimal()?;
    out.normalize_assign();
    Some(out)
}

// π, π/2, π/4 and 2π to 56 decimal places. 2π doesn't fit in 192 bits at 57.
const PI_WIDE: DecWide = DecWide {
    data: [3611813713, 3950861136, 2240403119, 3923754619, 1017014758, 214956492],
    scale: 56,
    negative: false,
};
const HALF_PI_WIDE: DecWide = DecWide {
    data: [1805906857, 4122914216, 3267685207, 1961877309, 508507379, 107478246],
    scale: 56,
    negative: false,
};
const QUARTER_PI_WIDE: DecWide = DecWide {
    data: [902953428, 4208940756, 3781326251, 3128422302, 254253689, 53739123],
    scale: 56,
    negative: false,
};
const TWO_PI_WIDE: DecWide = DecWide {
    data: [2928660131, 3606754977, 185838943, 3552541943, 2034029517, 429912984],
    scale: 56,
    negative: false,
};

// 2π split in two for reducing large arguments: TWO_PI_HI is 2π cut to 28 significant digits
// (6.283185307179586476925286766), so its product with any quotient below 2^96 is exact in 192 bits,
// and TWO_PI_LO is the rest (5.59005768394338798750211641950e-28).
const TWO_PI_HI: DecWide = DecWide {
    data: [220494190, 37174913, 340612158, 0, 0, 0],
    scale: 27,
    negative: false,
};
const TWO_PI_LO: DecWide = DecWide {
    data: [1369313886, 1088958313, 238992354, 7, 0, 0],
    scale: 57,
    negative: false,
};

// Arguments below this need no reduction: the series is used on them directly.
const BELOW_QUARTER_PI: Decimal = Decimal::from_parts(785, 0, 0, false, 3);

fn wide_sub(a: &DecWide, b: &DecWide) -> Option<DecWide> {
    let mut negated = b.clone();
    negated.negate();
    a.checked_add(&negated)
}

fn wide_lt(a: &DecWide, b: &DecWide) -> Option<bool> {
    let difference = wide_sub(a, b)?;
    Some(difference.negative && !difference.is_zero())
}

/// Reduces |value| to [0, 2π) in 192-bit precision. The 28-digit `Decimal::TWO_PI` would leave the
/// error of its last digit in the result once for every multiple of 2π taken away.
fn reduce_to_two_pi(value: &Decimal) -> Option<DecWide> {
    let abs = value.abs();
    let mut r = DecWide::from_decimal(&abs);
    if abs >= Decimal::TWO_PI {
        // The quotient can be one off; the loops below correct it.
        let q = DecWide::from_decimal(&(abs / Decimal::TWO_PI).floor());
        r = wide_sub(&r, &q.checked_mul(&TWO_PI_HI)?)?;
        // At 57 places a value near 2π no longer fits in 192 bits, so the low part is subtracted at 56.
        let mut low = q.checked_mul(&TWO_PI_LO)?;
        low.reduce_scale_to(56);
        r = wide_sub(&r, &low)?;
    }
    // Put r on the 56-place scale of the constants once, rather than in every comparison and quadrant step.
    let mut two_pi = TWO_PI_WIDE;
    align_scales(&mut r, &mut two_pi)?;
    while r.negative && !r.is_zero() {
        r = r.checked_add(&TWO_PI_WIDE)?;
    }
    while !wide_lt(&r, &TWO_PI_WIDE)? {
        r = wide_sub(&r, &TWO_PI_WIDE)?;
    }
    Some(r)
}

// sin(x) = x - x³/3! + x⁵/5! - ..., for 0 <= x <= π/4.
fn sin_series(x: &DecWide) -> Option<DecWide> {
    let x2 = x.checked_mul(x)?;
    // term_{n+1} = -term_n * x² / ((2n+2)(2n+3))
    let mut result = x.clone();
    let mut term = x.clone();
    for n in 0..50u32 {
        let d = (2 * n + 2) * (2 * n + 3);
        term = term.checked_mul(&x2)?.checked_div_u32(d)?;
        term.negate();
        result = result.checked_add(&term)?;
        if term.magnitude_le_28() {
            break;
        }
    }
    Some(result)
}

// cos(x) = 1 - x²/2! + x⁴/4! - ..., for 0 <= x <= π/4.
fn cos_series(x: &DecWide) -> Option<DecWide> {
    let x2 = x.checked_mul(x)?;
    // term_{n+1} = -term_n * x² / ((2n+1)(2n+2))
    let mut result = DecWide::one();
    let mut term = DecWide::one();
    for n in 0..50u32 {
        let d = (2 * n + 1) * (2 * n + 2);
        term = term.checked_mul(&x2)?.checked_div_u32(d)?;
        term.negate();
        result = result.checked_add(&term)?;
        if term.magnitude_le_28() {
            break;
        }
    }
    Some(result)
}

/// sin(r) for 0 <= r < 2π, with the quadrant steps done against the 56-place π.
fn sin_reduced(mut r: DecWide) -> Option<DecWide> {
    let mut negate = false;
    if !wide_lt(&r, &PI_WIDE)? {
        // sin(r) = -sin(r - π)
        r = wide_sub(&r, &PI_WIDE)?;
        negate = true;
    }
    if wide_lt(&HALF_PI_WIDE, &r)? {
        // sin(r) = sin(π - r)
        r = wide_sub(&PI_WIDE, &r)?;
    }
    let mut result = if wide_lt(&QUARTER_PI_WIDE, &r)? {
        // sin(r) = cos(π/2 - r)
        cos_series(&wide_sub(&HALF_PI_WIDE, &r)?)?
    } else {
        sin_series(&r)?
    };
    if negate {
        result.negate();
    }
    Some(result)
}

/// cos(r) for 0 <= r < 2π, with the quadrant steps done against the 56-place π.
fn cos_reduced(mut r: DecWide) -> Option<DecWide> {
    let mut negate = false;
    if !wide_lt(&r, &PI_WIDE)? {
        // cos(r) = -cos(r - π)
        r = wide_sub(&r, &PI_WIDE)?;
        negate = !negate;
    }
    if wide_lt(&HALF_PI_WIDE, &r)? {
        // cos(r) = -cos(π - r)
        r = wide_sub(&PI_WIDE, &r)?;
        negate = !negate;
    }
    let mut result = if wide_lt(&QUARTER_PI_WIDE, &r)? {
        // cos(r) = sin(π/2 - r)
        sin_series(&wide_sub(&HALF_PI_WIDE, &r)?)?
    } else {
        cos_series(&r)?
    };
    if negate {
        result.negate();
    }
    Some(result)
}

/// Rounds `value` to a `Decimal` and removes trailing zeros.
fn finish_trig(value: &DecWide) -> Option<Decimal> {
    let mut out = value.to_decimal()?;
    out.normalize_assign();
    Some(out)
}

/// Compute sin(x) using 192-bit intermediate precision.
pub(crate) fn sin_wide(value: &Decimal) -> Option<Decimal> {
    if value.is_zero() {
        return Some(Decimal::ZERO);
    }
    let abs = value.abs();
    let mut result = if abs < BELOW_QUARTER_PI {
        sin_series(&DecWide::from_decimal(&abs))?
    } else {
        sin_reduced(reduce_to_two_pi(value)?)?
    };
    if value.is_sign_negative() {
        result.negate();
    }
    finish_trig(&result)
}

/// Compute cos(x) using 192-bit intermediate precision.
pub(crate) fn cos_wide(value: &Decimal) -> Option<Decimal> {
    if value.is_zero() {
        return Some(Decimal::ONE);
    }
    let abs = value.abs();
    if abs < BELOW_QUARTER_PI {
        return finish_trig(&cos_series(&DecWide::from_decimal(&abs))?);
    }
    finish_trig(&cos_reduced(reduce_to_two_pi(value)?)?)
}

/// Compute tan(x) as sin(x) / cos(x) in 192-bit precision, rounded to a `Decimal` once. `None` if the
/// result is too large for a `Decimal`.
pub(crate) fn tan_wide(value: &Decimal) -> Option<Decimal> {
    if value.is_zero() {
        return Some(Decimal::ZERO);
    }
    let abs = value.abs();
    let (sin, cos) = if abs < BELOW_QUARTER_PI {
        let x = DecWide::from_decimal(&abs);
        (sin_series(&x)?, cos_series(&x)?)
    } else {
        let r = reduce_to_two_pi(value)?;
        (sin_reduced(r.clone())?, cos_reduced(r)?)
    };
    let mut result = div_to_decimal(&sin, &cos)?;
    if value.is_sign_negative() {
        result = -result;
    }
    Some(result)
}

/// `a / b` rounded to a `Decimal` once, without trailing zeros. `None` if `b` is zero or the quotient
/// doesn't fit in a `Decimal`. The quotient is taken from a 28-digit `Decimal` reciprocal of `b`
/// refined by one Newton step, r₁ = r₀(2 - b·r₀), which leaves about 56 correct digits.
fn div_to_decimal(a: &DecWide, b: &DecWide) -> Option<Decimal> {
    if b.is_zero() {
        return None;
    }
    if a.is_zero() {
        return Some(Decimal::ZERO);
    }
    // n is b's mantissa with the decimal point moved so that 0.5 <= n < 10, i.e. b = n * 10^(point - b.scale).
    let upper = upper_word_6(&b.data);
    let bits = upper as u32 * 32 + (32 - b.data[upper].leading_zeros());
    let point = bits * 30103 / 100000;
    let n = DecWide {
        data: b.data,
        scale: point,
        negative: false,
    };
    let r0 = DecWide::from_decimal(&Decimal::ONE.checked_div(n.to_decimal()?)?);
    let r1 = r0.checked_mul(&wide_sub(&DecWide::from_decimal(&Decimal::TWO), &n.checked_mul(&r0)?)?)?;
    let mut quotient = a.checked_mul(&r1)?;
    quotient.negative = a.negative != b.negative;
    // a / b = (a / n) * 10^(b.scale - point)
    let scale = quotient.scale as i64 - (b.scale as i64 - point as i64);
    if scale < 0 {
        // At least 10 times the 192-bit mantissa: far beyond Decimal::MAX.
        return None;
    }
    quotient.scale = scale as u32;
    finish_trig(&quotient)
}

#[cfg(test)]
mod test {
    use super::*;

    /// The product as `checked_mul` computed it before, with 32 bit limbs, to check `mul_192`
    /// against.
    fn mul_192_reference(a: &[u32; 6], b: &[u32; 6]) -> [u32; 12] {
        let mut product = [0u32; 12];
        let a_upper = upper_word_6(a);
        let b_upper = upper_word_6(b);
        for (i, &a_word) in a.iter().enumerate().take(a_upper + 1) {
            if a_word == 0 {
                continue;
            }
            let mut carry: u64 = 0;
            for (j, &b_word) in b.iter().enumerate().take(b_upper + 1) {
                let pos = i + j;
                carry += (a_word as u64) * (b_word as u64) + (product[pos] as u64);
                product[pos] = carry as u32;
                carry >>= 32;
            }
            let mut pos = i + b_upper + 1;
            while carry > 0 && pos < 12 {
                carry += product[pos] as u64;
                product[pos] = carry as u32;
                carry >>= 32;
                pos += 1;
            }
        }
        product
    }

    /// Words at the edges: zero and all ones in each limb and half limb, so that every carry is
    /// taken and leading zero limbs are skipped.
    fn edge_words() -> impl Iterator<Item = [u32; 6]> {
        let max = u32::MAX;
        let mut values = alloc::vec![
            [0; 6],
            [1, 0, 0, 0, 0, 0],
            [max; 6],
            [0, 0, 0, 0, 0, 1],
            [0, 0, 0, 0, 0, max]
        ];
        for i in 0..6 {
            let mut single = [0; 6];
            single[i] = max;
            values.push(single);
            let mut up_to = [0; 6];
            up_to[..=i].fill(max);
            values.push(up_to);
            let mut low_zero = [max; 6];
            low_zero[..=i].fill(0);
            values.push(low_zero);
        }
        values.into_iter()
    }

    #[test]
    fn mul_192_is_the_reference_at_the_edges() {
        for a in edge_words() {
            for b in edge_words() {
                assert_eq!(mul_192_reference(&a, &b), mul_192(&a, &b), "{a:?} * {b:?}");
            }
        }
    }

    #[test]
    fn mul_192_is_the_reference_for_random_words() {
        // xorshift, seeded so that a failure can be reproduced
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut words = move || {
            // as many words as the random length, so that each number of leading zeros is taken
            let len = (next() % 7) as usize;
            let mut words = [0u32; 6];
            for word in words.iter_mut().take(len) {
                *word = next() as u32;
            }
            words
        };
        for _ in 0..200_000 {
            let (a, b) = (words(), words());
            assert_eq!(mul_192_reference(&a, &b), mul_192(&a, &b), "{a:?} * {b:?}");
        }
    }

    #[test]
    fn mul_192_is_the_product_of_u64() {
        for (a, b) in [
            (0u64, 0u64),
            (1, u64::MAX),
            (u64::MAX, u64::MAX),
            (0x1234_5678_9ABC_DEF0, 0xFEDC_BA98),
        ] {
            let product = u128::from(a) * u128::from(b);
            let words = |value: u64| [value as u32, (value >> 32) as u32, 0, 0, 0, 0];
            let expected = [
                product as u32,
                (product >> 32) as u32,
                (product >> 64) as u32,
                (product >> 96) as u32,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
            ];
            assert_eq!(expected, mul_192(&words(a), &words(b)), "{a} * {b}");
        }
    }

    /// The words divided by `10^exponent` with a divisor which is only known at runtime, as the
    /// division was done before, to check `div_words_by_power_of_10` against.
    fn div_words_reference<const N: usize>(data: &mut [u32; N], upper: usize, exponent: usize) -> u32 {
        let power = POWERS_10[exponent];
        let mut remainder = 0u32;
        for i in (0..=upper).rev() {
            let num = (data[i] as u64) + ((remainder as u64) << 32);
            data[i] = (num / power as u64) as u32;
            remainder = (num as u32).wrapping_sub(data[i].wrapping_mul(power));
        }
        remainder
    }

    fn assert_same_as_reference<const N: usize>(words: [u32; N], upper: usize) {
        for exponent in 0..=9 {
            let (mut expected, mut actual) = (words, words);
            let expected_remainder = div_words_reference(&mut expected, upper, exponent);
            let actual_remainder = div_words_by_power_of_10(&mut actual, upper, exponent);
            assert_eq!(
                (expected, expected_remainder),
                (actual, actual_remainder),
                "{words:?} up to {upper} / 10^{exponent}"
            );
        }
    }

    #[test]
    fn division_by_powers_of_10_is_the_reference_at_the_edges() {
        let max = u32::MAX;
        for word in [0, 1, 9, 10, 999_999_999, 1_000_000_000, 1_000_000_001, max - 1, max] {
            for upper in 0..12 {
                let mut words = [0u32; 12];
                words[..=upper].fill(word);
                assert_same_as_reference(words, upper);
                // only the top word set, or only the lowest
                let mut top = [0u32; 12];
                top[upper] = word;
                assert_same_as_reference(top, upper);
                let mut low = [0u32; 12];
                low[0] = word;
                assert_same_as_reference(low, upper);
            }
            assert_same_as_reference([word; 6], 5);
        }
    }

    #[test]
    fn division_by_powers_of_10_is_the_reference_for_random_words() {
        // xorshift, seeded so that a failure can be reproduced
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..20_000 {
            let mut words = [0u32; 12];
            for word in words.iter_mut() {
                *word = next() as u32;
            }
            let upper = (next() % 12) as usize;
            assert_same_as_reference(words, upper);
            let mut short = [0u32; 6];
            short.copy_from_slice(&words[..6]);
            assert_same_as_reference(short, upper.min(5));
        }
    }

    /// `words / 10^digits`, rounded half to even, computed one digit at a time: a check of
    /// `rescale_buf` which does not share its steps or its rounding.
    fn rounded_quotient<const N: usize>(mut words: [u32; N], digits: i32) -> [u32; N] {
        let mut highest_dropped = 0;
        let mut lower_dropped = false;
        for _ in 0..digits {
            lower_dropped |= highest_dropped != 0;
            let mut remainder = 0u64;
            for word in words.iter_mut().rev() {
                let num = (remainder << 32) | u64::from(*word);
                *word = (num / 10) as u32;
                remainder = num % 10;
            }
            highest_dropped = remainder;
        }
        let odd = words[0] & 1 != 0;
        if highest_dropped > 5 || (highest_dropped == 5 && (lower_dropped || odd)) {
            add_one(&mut words);
        }
        words
    }

    /// Checks that, if `rescale_buf` succeeds, the result is the input rounded half to even at
    /// the scale it chose. Returns the number of digits it removed, if it succeeded.
    fn assert_rescale_rounds_half_to_even<const N: usize, const TARGET: usize>(
        words: [u32; N],
        scale: i32,
    ) -> Option<i32> {
        let mut data = words;
        let mut upper = words.iter().rposition(|it| *it != 0).unwrap_or(0);
        let mut new_scale = scale;
        rescale_buf::<N, TARGET>(&mut data, &mut upper, &mut new_scale)?;
        assert_eq!(
            rounded_quotient(words, scale - new_scale),
            data,
            "{words:?} at scale {scale}, to scale {new_scale}"
        );
        Some(scale - new_scale)
    }

    fn xorshift(seed: u64) -> impl FnMut() -> u64 {
        let mut state = seed;
        move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        }
    }

    fn words<const N: usize>(value: u128) -> [u32; N] {
        let mut words = [0u32; N];
        for (i, word) in words.iter_mut().enumerate().take(4) {
            *word = (value >> (32 * i)) as u32;
        }
        words
    }

    /// `quotient * 10^digits + dropped`, where `quotient` is `ones` words of all ones
    fn ones_then_digits<const N: usize>(ones: usize, digits: u32, dropped: u128) -> [u32; N] {
        let mut value = [0u32; N];
        value[..ones].fill(u32::MAX);
        for _ in 0..digits {
            let mut carry = 0u64;
            for word in value.iter_mut() {
                carry += u64::from(*word) * 10;
                *word = carry as u32;
                carry >>= 32;
            }
        }
        let mut carry = 0u128;
        for (i, word) in value.iter_mut().enumerate() {
            carry += u128::from(*word) + if i < 4 { (dropped >> (32 * i)) & 0xFFFF_FFFF } else { 0 };
            *word = carry as u32;
            carry >>= 32;
        }
        value
    }

    #[test]
    fn to_decimal_rounds_half_to_even() {
        // nine more digits than fit, at scale 37: to_decimal removes them to get to scale 28
        let odd: u128 = 12_345_678_901_234_567_890_123_456_789;
        let even = odd - 1;
        for (kept, dropped, expected) in [
            (odd, 0, "1.2345678901234567890123456789"),
            (odd, 1, "1.2345678901234567890123456789"),
            (odd, 2, "1.2345678901234567890123456789"),
            (odd, 499_999_999, "1.2345678901234567890123456789"),
            (odd, 500_000_000, "1.2345678901234567890123456790"),
            (odd, 999_999_999, "1.2345678901234567890123456790"),
            (even, 1, "1.2345678901234567890123456788"),
            (even, 2, "1.2345678901234567890123456788"),
            (even, 500_000_000, "1.2345678901234567890123456788"),
            (even, 500_000_001, "1.2345678901234567890123456789"),
        ] {
            let value = DecWide {
                data: words(kept * 1_000_000_000 + dropped),
                scale: 37,
                negative: false,
            };
            let mut text = alloc::string::String::new();
            core::fmt::Write::write_fmt(&mut text, format_args!("{}", value.to_decimal().unwrap())).unwrap();
            assert_eq!(expected, text, "{kept} with {dropped} dropped");
        }
    }

    #[test]
    fn half_with_digits_dropped_before_rounds_up() {
        // 18 digits to remove in two steps: the last leaves exactly half, the first leaves a 1
        let even: u128 = 12_345_678_901_234_567_890_123_456_788;
        let dropped = [1u32, 500_000_000];
        // even * 10^18 + 500_000_000 * 10^9 + 1, as words
        let mut value = words::<6>(even);
        for &part in dropped.iter().rev() {
            let mut carry = u64::from(part);
            for word in value.iter_mut() {
                carry += u64::from(*word) * 1_000_000_000;
                *word = carry as u32;
                carry >>= 32;
            }
        }
        let decimal = DecWide {
            data: value,
            scale: 46,
            negative: false,
        }
        .to_decimal()
        .unwrap();
        assert_eq!(Decimal::from_i128_with_scale((even + 1) as i128, 28), decimal);
    }

    #[test]
    fn to_decimal_rounds_again_after_rounding_up_past_96_bits() {
        // 2^96 - 1 + 0.56: rounding up carries past 96 bits, and the division by 10 which follows
        // leaves ...033.6, which rounds to ...034
        let value = DecWide {
            data: words(792_281_625_142_643_375_935_439_503_356),
            scale: 2,
            negative: false,
        };
        assert_eq!(
            Decimal::from_i128_with_scale(7_922_816_251_426_433_759_354_395_034, 0),
            value.to_decimal().unwrap()
        );
    }

    #[test]
    fn rounding_up_past_the_target_rounds_again() {
        // A quotient of all ones which is rounded up carries into the next word, and is divided by
        // 10 once more: that is rounded too, not truncated. Each number of digits below the
        // quotient reaches this at some scale, for both buffer sizes.
        for digits in 1..=37u32 {
            for dropped in [10u128.pow(digits) / 2 + 1, 10u128.pow(digits) - 1] {
                // the rescale of a product: 192 bits
                let value = ones_then_digits::<12>(6, digits, dropped);
                let carried = (digits as i32..=digits as i32 + 57)
                    .filter(|&scale| {
                        assert_rescale_rounds_half_to_even::<12, 5>(value, scale) == Some(digits as i32 + 1)
                    })
                    .count();
                assert!(carried > 0, "{digits} digits below 192 bits");
                // to_decimal: 96 bits
                if digits <= 28 {
                    let value = ones_then_digits::<6>(3, digits, dropped);
                    let carried = (digits as i32..=digits as i32 + 28)
                        .filter(|&scale| {
                            assert_rescale_rounds_half_to_even::<6, 2>(value, scale) == Some(digits as i32 + 1)
                        })
                        .count();
                    assert!(carried > 0, "{digits} digits below 96 bits");
                }
            }
        }
    }

    #[test]
    fn rescale_rounds_half_to_even_for_random_values() {
        let mut next = xorshift(0x9E37_79B9_7F4A_7C15);
        let mut succeeded = 0;
        for _ in 0..50_000 {
            let len = (next() % 13) as usize;
            let mut wide = [0u32; 12];
            for word in wide.iter_mut().take(len) {
                *word = next() as u32;
            }
            succeeded +=
                usize::from(assert_rescale_rounds_half_to_even::<12, 5>(wide, (next() % 121) as i32).is_some());
            let mut short = [0u32; 6];
            short.copy_from_slice(&wide[..6]);
            succeeded += usize::from(assert_rescale_rounds_half_to_even::<6, 2>(short, (next() % 61) as i32).is_some());
        }
        // most inputs have a scale which allows the rescale
        assert!(succeeded > 50_000, "{succeeded}");
    }
}
