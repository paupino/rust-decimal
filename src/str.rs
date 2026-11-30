use crate::{
    Decimal,
    constants::{BYTES_TO_OVERFLOW_U64, MAX_SCALE, MAX_STR_BUFFER_SIZE, OVERFLOW_U96, WILL_OVERFLOW_U64},
    error::{Error, tail_error},
    ops::array::{add_by_internal_flattened, add_one_internal, div_by_u32, is_all_zero, mul_by_u32},
};

use arrayvec::{ArrayString, ArrayVec};

#[cfg(feature = "alloc")]
use alloc::{string::String, vec::Vec};

/// The two digits of each number from 0 to 99, so that digits can be written two at a time.
const DIGIT_PAIRS: &[u8; 200] = b"\
    0001020304050607080910111213141516171819\
    2021222324252627282930313233343536373839\
    4041424344454647484950515253545556575859\
    6061626364656667686970717273747576777879\
    8081828384858687888990919293949596979899";

/// As many zeros as the largest precision which is written as digits.
const ZEROS: &str = "0000000000000000000000000000";
const _: () = assert!(ZEROS.len() == MAX_SCALE as usize);

/// Writes `value`, which is below 100, as two digits ending at `end`.
#[inline]
fn write_digit_pair(buffer: &mut [u8], end: usize, value: usize) {
    buffer[end - 2..end].copy_from_slice(&DIGIT_PAIRS[value * 2..value * 2 + 2]);
}

/// Writes the decimal digits of a 96 bit mantissa to the end of `buffer`, and returns the index of
/// the first digit. Zero has no digits.
///
/// Above 64 bits, the 96 bit division gives nine digits at a time instead of one. The rest is done
/// with native 64 bit division, two digits at a time.
#[inline]
fn write_mantissa_digits(mut working: [u32; 3], buffer: &mut [u8; MAX_STR_BUFFER_SIZE]) -> usize {
    let mut start = buffer.len();
    while working[2] != 0 {
        // The quotient is at least 2^64 / 10^9, so there are digits before these nine: their
        // leading zeros are digits too.
        let mut chunk = div_by_u32(&mut working, 1_000_000_000) as usize;
        for _ in 0..4 {
            write_digit_pair(buffer, start, chunk % 100);
            chunk /= 100;
            start -= 2;
        }
        start -= 1;
        buffer[start] = b'0' + chunk as u8;
    }
    let mut low = (u64::from(working[1]) << 32) | u64::from(working[0]);
    while low >= 100 {
        write_digit_pair(buffer, start, (low % 100) as usize);
        low /= 100;
        start -= 2;
    }
    if low >= 10 {
        write_digit_pair(buffer, start, low as usize);
        start -= 2;
    } else if low > 0 {
        start -= 1;
        buffer[start] = b'0' + low as u8;
    }
    start
}

// impl that doesn't allocate for serialization purposes.
pub(crate) fn to_str_internal(
    value: &Decimal,
    append_sign: bool,
    precision: Option<usize>,
) -> (ArrayString<MAX_STR_BUFFER_SIZE>, Option<usize>) {
    // Get the scale - where we need to put the decimal point
    let scale = value.scale() as usize;

    // The digits of the mantissa as ASCII, with leading zeros so that there is a digit for each
    // place of the scale. A mantissa has at most 29 digits and the scale is at most 28. They are
    // pushed one by one rather than as a `str`, as checking that they are UTF-8 costs more than
    // that for the short numbers which are the most common.
    let mut buffer = [b'0'; MAX_STR_BUFFER_SIZE];
    let start = write_mantissa_digits(value.mantissa_array3(), &mut buffer).min(buffer.len() - scale);
    let digits = &buffer[start..];

    let (prec, additional) = match precision {
        Some(prec) => {
            let max: usize = MAX_SCALE.into();
            if prec > max {
                (max, Some(prec - max))
            } else {
                (prec, None)
            }
        }
        None => (scale, None),
    };

    let (whole, fraction) = digits.split_at(digits.len() - scale);
    let mut rep = ArrayString::new();
    // Append the negative sign if necessary while also keeping track of the length of an "empty" string representation
    let empty_len = if append_sign && value.is_sign_negative() {
        rep.push('-');
        1
    } else {
        0
    };
    for &b in whole {
        rep.push(char::from(b));
    }
    if prec > 0 {
        if whole.is_empty() {
            rep.push('0');
        }
        rep.push('.');
        // A precision below the scale truncates, one above it pads with zeros.
        let shown = prec.min(fraction.len());
        for &b in &fraction[..shown] {
            rep.push(char::from(b));
        }
        rep.push_str(&ZEROS[..prec - shown]);
    }

    // corner case for when we truncated everything in a low fractional
    if rep.len() == empty_len {
        rep.push('0');
    }

    (rep, additional)
}

/// Writes `digits` followed by `zeros` more zeros, padded the same way as
/// [`core::fmt::Formatter::pad_integral`] with an empty prefix, so the `#` flag has no effect. The
/// precision has no upper bound, so the zeros are written directly rather than collected into a
/// buffer first.
pub(crate) fn pad_integral_with_trailing_zeros(
    f: &mut core::fmt::Formatter<'_>,
    is_nonnegative: bool,
    digits: &str,
    zeros: usize,
) -> core::fmt::Result {
    use core::fmt::{Alignment, Write};

    fn write_zeros(f: &mut core::fmt::Formatter<'_>, mut n: usize) -> core::fmt::Result {
        const ZEROS: &str = "0000000000000000000000000000000000000000000000000000000000000000";
        while n > 0 {
            let chunk = n.min(ZEROS.len());
            f.write_str(&ZEROS[..chunk])?;
            n -= chunk;
        }
        Ok(())
    }

    fn write_fill(f: &mut core::fmt::Formatter<'_>, fill: char, n: usize) -> core::fmt::Result {
        (0..n).try_for_each(|_| f.write_char(fill))
    }

    let sign = if !is_nonnegative {
        "-"
    } else if f.sign_plus() {
        "+"
    } else {
        ""
    };
    let len = sign.len().saturating_add(digits.len()).saturating_add(zeros);
    let padding = f.width().map_or(0, |width| width.saturating_sub(len));

    // As with `pad_integral`, zero padding goes between the sign and the digits and ignores the
    // alignment. Other padding is aligned to the right unless the formatter says otherwise.
    if f.sign_aware_zero_pad() {
        f.write_str(sign)?;
        write_zeros(f, padding)?;
        f.write_str(digits)?;
        return write_zeros(f, zeros);
    }
    let (pre, post) = match f.align() {
        Some(Alignment::Left) => (0, padding),
        Some(Alignment::Center) => (padding / 2, padding.div_ceil(2)),
        Some(Alignment::Right) | None => (padding, 0),
    };
    let fill = f.fill();
    write_fill(f, fill, pre)?;
    f.write_str(sign)?;
    f.write_str(digits)?;
    write_zeros(f, zeros)?;
    write_fill(f, fill, post)
}

#[cfg(feature = "alloc")]
pub(crate) fn fmt_scientific_notation(
    value: &Decimal,
    exponent_symbol: &str,
    f: &mut core::fmt::Formatter<'_>,
) -> core::fmt::Result {
    #[cfg(all(not(feature = "std"), feature = "alloc"))]
    use alloc::string::ToString;

    // Get the scale - this is the e value. With multiples of 10 this may get bigger.
    let mut exponent = -(value.scale() as isize);

    // Convert the integral to a string
    let mut chars = Vec::new();
    let mut working = value.mantissa_array3();
    while !is_all_zero(&working) {
        let remainder = div_by_u32(&mut working, 10u32);
        chars.push(char::from(b'0' + remainder as u8));
    }

    if chars.is_empty() {
        chars.push('0');
        exponent = 0;
    }

    // First of all, apply scientific notation rules. That is:
    //  1. If non-zero digit comes first, move decimal point left so that e is a positive integer
    //  2. If decimal point comes first, move decimal point right until after the first non-zero digit
    // Since decimal notation naturally lends itself this way, we just need to inject the decimal
    // point in the right place and adjust the exponent accordingly.

    let len = chars.len();
    let mut rep;
    // We either are operating with a precision specified, or on defaults. Defaults will perform "smart"
    // reduction of precision.
    if let Some(precision) = f.precision() {
        if len > 1 {
            // If we're zero precision AND it's trailing zeros then strip them
            if precision == 0 && chars.iter().take(len - 1).all(|c| *c == '0') {
                rep = chars.iter().skip(len - 1).collect::<String>();
            } else {
                // We may still be zero precision, however we aren't trailing zeros
                if precision > 0 {
                    chars.insert(len - 1, '.');
                }
                rep = chars
                    .iter()
                    .rev()
                    // Add on extra zeros according to the precision. At least one, since we added a decimal place.
                    .chain(core::iter::repeat(&'0'))
                    .take(if precision == 0 { 1 } else { 2 + precision })
                    .collect::<String>();
            }
            exponent += (len - 1) as isize;
        } else if precision > 0 {
            // We have precision that we want to add
            chars.push('.');
            rep = chars
                .iter()
                .chain(core::iter::repeat(&'0'))
                .take(2 + precision)
                .collect::<String>();
        } else {
            rep = chars.iter().collect::<String>();
        }
    } else if len > 1 {
        // If the number is just trailing zeros then we treat it like 0 precision
        if chars.iter().take(len - 1).all(|c| *c == '0') {
            rep = chars.iter().skip(len - 1).collect::<String>();
        } else {
            // Otherwise, we need to insert a decimal place and make it a scientific number
            chars.insert(len - 1, '.');
            rep = chars.iter().rev().collect::<String>();
        }
        exponent += (len - 1) as isize;
    } else {
        rep = chars.iter().collect::<String>();
    }

    rep.push_str(exponent_symbol);
    rep.push_str(&exponent.to_string());
    f.pad_integral(value.is_sign_positive(), "", &rep)
}

// dedicated implementation for the most common case.
#[inline]
pub(crate) fn parse_str_radix_10(str: &str) -> Result<Decimal, Error> {
    let bytes = str.as_bytes();
    if bytes.len() < BYTES_TO_OVERFLOW_U64 {
        parse_str_radix_10_dispatch::<false, true>(bytes)
    } else {
        parse_str_radix_10_dispatch::<true, true>(bytes)
    }
}

#[inline]
pub(crate) fn parse_str_radix_10_exact(str: &str) -> Result<Decimal, Error> {
    let bytes = str.as_bytes();
    if bytes.len() < BYTES_TO_OVERFLOW_U64 {
        parse_str_radix_10_dispatch::<false, false>(bytes)
    } else {
        parse_str_radix_10_dispatch::<true, false>(bytes)
    }
}

#[inline]
fn parse_str_radix_10_dispatch<const BIG: bool, const ROUND: bool>(bytes: &[u8]) -> Result<Decimal, Error> {
    match bytes {
        [b, rest @ ..] => byte_dispatch_u64::<false, false, false, BIG, true, ROUND>(rest, 0, 0, *b),
        [] => tail_error(crate::Error::EmptyData),
    }
}

#[inline]
fn overflow_64(val: u64) -> bool {
    val >= WILL_OVERFLOW_U64
}

#[inline]
pub fn overflow_128(val: u128) -> bool {
    val >= OVERFLOW_U96
}

/// Dispatch the next byte:
///
/// * POINT - a decimal point has been seen
/// * NEG - we've encountered a `-` and the number is negative
/// * HAS - a digit has been encountered (when HAS is false it's invalid)
/// * BIG - a number that uses 96 bits instead of only 64 bits
/// * FIRST - true if it is the first byte in the string
#[inline]
fn dispatch_next<const POINT: bool, const NEG: bool, const HAS: bool, const BIG: bool, const ROUND: bool>(
    bytes: &[u8],
    data64: u64,
    scale: u8,
) -> Result<Decimal, Error> {
    if let Some((next, bytes)) = bytes.split_first() {
        byte_dispatch_u64::<POINT, NEG, HAS, BIG, false, ROUND>(bytes, data64, scale, *next)
    } else {
        handle_data::<NEG, HAS>(data64 as u128, scale)
    }
}

/// Dispatch the next non-digit byte:
///
/// * POINT - a decimal point has been seen
/// * NEG - we've encountered a `-` and the number is negative
/// * HAS - a digit has been encountered (when HAS is false it's invalid)
/// * BIG - a number that uses 96 bits instead of only 64 bits
/// * FIRST - true if it is the first byte in the string
/// * ROUND - attempt to round underflow
#[inline(never)]
fn non_digit_dispatch_u64<
    const POINT: bool,
    const NEG: bool,
    const HAS: bool,
    const BIG: bool,
    const FIRST: bool,
    const ROUND: bool,
>(
    bytes: &[u8],
    data64: u64,
    scale: u8,
    b: u8,
) -> Result<Decimal, Error> {
    match b {
        b'-' if FIRST && !HAS => dispatch_next::<false, true, false, BIG, ROUND>(bytes, data64, scale),
        b'+' if FIRST && !HAS => dispatch_next::<false, false, false, BIG, ROUND>(bytes, data64, scale),
        b'_' if HAS => handle_separator::<POINT, NEG, BIG, ROUND>(bytes, data64, scale),
        b => tail_invalid_digit(b),
    }
}

#[inline]
fn byte_dispatch_u64<
    const POINT: bool,
    const NEG: bool,
    const HAS: bool,
    const BIG: bool,
    const FIRST: bool,
    const ROUND: bool,
>(
    bytes: &[u8],
    data64: u64,
    scale: u8,
    b: u8,
) -> Result<Decimal, Error> {
    match b {
        b'0'..=b'9' => handle_digit_64::<POINT, NEG, BIG, ROUND>(bytes, data64, scale, b - b'0'),
        b'.' if !POINT => handle_point::<NEG, HAS, BIG, ROUND>(bytes, data64, scale),
        b => non_digit_dispatch_u64::<POINT, NEG, HAS, BIG, FIRST, ROUND>(bytes, data64, scale, b),
    }
}

#[inline(never)]
fn handle_digit_64<const POINT: bool, const NEG: bool, const BIG: bool, const ROUND: bool>(
    bytes: &[u8],
    data64: u64,
    scale: u8,
    digit: u8,
) -> Result<Decimal, Error> {
    // we have already validated that we cannot overflow
    let data64 = data64 * 10 + digit as u64;
    let scale = if POINT { scale + 1 } else { 0 };
    // Leading zeros (and separators between them) don't change the value. Skip them in a loop
    // rather than recursing once per byte, which overflows the stack for long runs.
    let bytes = if !POINT && data64 == 0 {
        skip_leading_zeros(bytes)
    } else {
        bytes
    };

    if let Some((next, bytes)) = bytes.split_first() {
        let next = *next;
        if POINT && BIG && scale >= 28 {
            if ROUND {
                maybe_round(data64 as u128, next, bytes, scale, POINT, NEG)
            } else {
                exact_tail::<NEG>(data64 as u128, scale, next, bytes)
            }
        } else if BIG && overflow_64(data64) {
            handle_full_128::<POINT, NEG, ROUND>(data64 as u128, bytes, scale, next)
        } else {
            byte_dispatch_u64::<POINT, NEG, true, BIG, false, ROUND>(bytes, data64, scale, next)
        }
    } else {
        let data: u128 = data64 as u128;

        handle_data::<NEG, true>(data, scale)
    }
}

#[inline(never)]
fn handle_point<const NEG: bool, const HAS: bool, const BIG: bool, const ROUND: bool>(
    bytes: &[u8],
    data64: u64,
    scale: u8,
) -> Result<Decimal, Error> {
    dispatch_next::<true, NEG, HAS, BIG, ROUND>(bytes, data64, scale)
}

#[inline(never)]
fn handle_separator<const POINT: bool, const NEG: bool, const BIG: bool, const ROUND: bool>(
    bytes: &[u8],
    data64: u64,
    scale: u8,
) -> Result<Decimal, Error> {
    dispatch_next::<POINT, NEG, true, BIG, ROUND>(skip_separators(bytes), data64, scale)
}

/// Skips a run of digit separators, so that a long run costs one stack frame instead of one each.
#[inline]
fn skip_separators(mut bytes: &[u8]) -> &[u8] {
    while let [b'_', rest @ ..] = bytes {
        bytes = rest;
    }
    bytes
}

/// Skips a run of zeros and digit separators following a leading zero.
#[inline(never)]
#[cold]
fn skip_leading_zeros(mut bytes: &[u8]) -> &[u8] {
    while let [b'0' | b'_', rest @ ..] = bytes {
        bytes = rest;
    }
    bytes
}

#[inline(never)]
#[cold]
fn tail_invalid_digit(digit: u8) -> Result<Decimal, Error> {
    match digit {
        b'.' => tail_error(crate::Error::DuplicatedDecimalPoint),
        b'_' => tail_error(crate::Error::InvalidLeadingChar),
        _ => tail_error(crate::Error::InvalidCharacter),
    }
}

#[inline(never)]
#[cold]
fn handle_full_128<const POINT: bool, const NEG: bool, const ROUND: bool>(
    mut data: u128,
    bytes: &[u8],
    scale: u8,
    next_byte: u8,
) -> Result<Decimal, Error> {
    let b = next_byte;
    match b {
        b'0'..=b'9' => {
            let digit = u32::from(b - b'0');

            // If the data is going to overflow then we should go into recovery mode
            let next = (data * 10) + digit as u128;
            if overflow_128(next) {
                if !POINT {
                    return tail_error(crate::Error::ExceedsMaximumPossibleValue);
                }

                if ROUND {
                    maybe_round(data, next_byte, bytes, scale, POINT, NEG)
                } else {
                    Err(Error::Underflow)
                }
            } else {
                data = next;
                let scale = scale + POINT as u8;
                if let Some((next, bytes)) = bytes.split_first() {
                    let next = *next;
                    if POINT && scale >= 28 {
                        if ROUND {
                            // If it is an underscore at the rounding position we require slightly different handling to look ahead another digit
                            if next == b'_' {
                                // Skip consecutive underscores to find the next actual character
                                let mut remaining_bytes = bytes;
                                let mut next_char = None;
                                let mut after_char: &[u8] = &[];
                                while let Some((n, rest)) = remaining_bytes.split_first() {
                                    if *n != b'_' {
                                        next_char = Some(*n);
                                        after_char = rest;
                                        break;
                                    }
                                    remaining_bytes = rest;
                                }

                                if let Some(ch) = next_char {
                                    // Skip underscores and use the next character for rounding
                                    maybe_round(data, ch, after_char, scale, POINT, NEG)
                                } else {
                                    handle_data::<NEG, true>(data, scale)
                                }
                            } else {
                                // Otherwise, we round as usual
                                maybe_round(data, next, bytes, scale, POINT, NEG)
                            }
                        } else {
                            exact_tail::<NEG>(data, scale, next, bytes)
                        }
                    } else {
                        handle_full_128::<POINT, NEG, ROUND>(data, bytes, scale, next)
                    }
                } else {
                    handle_data::<NEG, true>(data, scale)
                }
            }
        }
        b'.' if !POINT => {
            // This call won't tail?
            if let Some((next, bytes)) = bytes.split_first() {
                handle_full_128::<true, NEG, ROUND>(data, bytes, scale, *next)
            } else {
                handle_data::<NEG, true>(data, scale)
            }
        }
        b'_' => {
            if let Some((next, bytes)) = skip_separators(bytes).split_first() {
                handle_full_128::<POINT, NEG, ROUND>(data, bytes, scale, *next)
            } else {
                handle_data::<NEG, true>(data, scale)
            }
        }
        b => tail_invalid_digit(b),
    }
}

/// Finishes an exact parse once all 28 fractional digits are in.
///
/// Another digit cannot be represented, so it is an underflow. A digit separator carries no
/// value, so any number of them may still follow.
#[inline(never)]
#[cold]
fn exact_tail<const NEG: bool>(data: u128, scale: u8, next_byte: u8, remaining: &[u8]) -> Result<Decimal, Error> {
    let mut tail = core::iter::once(next_byte).chain(remaining.iter().copied());
    match tail.find(|&b| b != b'_') {
        None => handle_data::<NEG, true>(data, scale),
        Some(b'0'..=b'9') => Err(Error::Underflow),
        Some(b) => tail_invalid_digit(b),
    }
}

#[inline(never)]
#[cold]
fn maybe_round(
    mut data: u128,
    next_byte: u8,
    remaining: &[u8],
    mut scale: u8,
    point: bool,
    negative: bool,
) -> Result<Decimal, Error> {
    let digit = match next_byte {
        b'0'..=b'9' => u32::from(next_byte - b'0'),
        b'_' => 0, // This is perhaps an error case, but keep this here for compatibility
        b'.' if !point => 0,
        b => return tail_invalid_digit(b),
    };

    // Round at midpoint
    if digit >= 5 {
        data += 1;

        // If the mantissa is now overflowing, round to the next
        // next least significant digit and discard precision
        if overflow_128(data) {
            if scale == 0 {
                return tail_error(crate::Error::ExceedsMaximumPossibleValue);
            }
            data += 4;
            data /= 10;
            scale -= 1;
        }
    }

    // Validate every byte after the rounding position.
    // Previously these bytes were silently dropped, accepting garbage like "1.000...5zzz".
    let mut seen_dot = point || next_byte == b'.';
    for &b in remaining {
        match b {
            b'0'..=b'9' | b'_' => {}
            b'.' if !seen_dot => seen_dot = true,
            b'.' => return tail_error(crate::Error::DuplicatedDecimalPoint),
            b => return tail_invalid_digit(b),
        }
    }

    if negative {
        handle_data::<true, true>(data, scale)
    } else {
        handle_data::<false, true>(data, scale)
    }
}

#[inline(never)]
fn tail_no_has() -> Result<Decimal, Error> {
    tail_error(crate::Error::NoDigits)
}

#[inline]
fn handle_data<const NEG: bool, const HAS: bool>(data: u128, scale: u8) -> Result<Decimal, Error> {
    debug_assert_eq!(data >> 96, 0);
    if !HAS {
        tail_no_has()
    } else {
        Ok(Decimal::from_parts(
            data as u32,
            (data >> 32) as u32,
            (data >> 64) as u32,
            NEG,
            scale as u32,
        ))
    }
}

pub(crate) fn parse_str_radix_n(str: &str, radix: u32) -> Result<Decimal, Error> {
    if str.is_empty() {
        return Err(crate::Error::EmptyData);
    }
    if radix < 2 {
        return Err(crate::Error::UnsupportedRadix);
    }
    if radix > 36 {
        // As per trait documentation
        return Err(crate::Error::UnsupportedRadix);
    }

    let mut offset = 0;
    let mut len = str.len();
    let bytes = str.as_bytes();
    let mut negative = false; // assume positive

    // handle the sign
    if bytes[offset] == b'-' {
        negative = true; // leading minus means negative
        offset += 1;
        len -= 1;
    } else if bytes[offset] == b'+' {
        // leading + allowed
        offset += 1;
        len -= 1;
    }

    // should now be at numeric part of the significand
    let mut digits_before_dot: i32 = -1; // digits before '.', -1 if no '.'
    let mut coeff = ArrayVec::<_, 96>::new(); // integer significand array

    // Supporting different radix
    let (max_n, max_alpha_lower, max_alpha_upper) = if radix <= 10 {
        (b'0' + (radix - 1) as u8, 0, 0)
    } else {
        let adj = (radix - 11) as u8;
        (b'9', adj + b'a', adj + b'A')
    };

    // Estimate the max precision. All in all, it needs to fit into 96 bits.
    // Rather than try to estimate, I've included the constants directly in here. We could,
    // perhaps, replace this with a formula if it's faster - though it does appear to be log2.
    let estimated_max_precision = match radix {
        2 => 96,
        3 => 61,
        4 => 48,
        5 => 42,
        6 => 38,
        7 => 35,
        8 => 32,
        9 => 31,
        10 => 28,
        11 => 28,
        12 => 27,
        13 => 26,
        14 => 26,
        15 => 25,
        16 => 24,
        17 => 24,
        18 => 24,
        19 => 23,
        20 => 23,
        21 => 22,
        22 => 22,
        23 => 22,
        24 => 21,
        25 => 21,
        26 => 21,
        27 => 21,
        28 => 20,
        29 => 20,
        30 => 20,
        31 => 20,
        32 => 20,
        33 => 20,
        34 => 19,
        35 => 19,
        36 => 19,
        _ => return Err(crate::Error::UnsupportedRadix),
    };

    let mut saw_digit = false;
    let mut maybe_round = false;
    while len > 0 {
        let b = bytes[offset];
        match b {
            b'0'..=b'9' => {
                if b > max_n {
                    return Err(crate::Error::InvalidCharacter);
                }
                saw_digit = true;
                let digit = u32::from(b - b'0');
                // Skip true leading zeros in the integer part: they carry no value and
                // would otherwise exhaust the precision budget, corrupting later digits.
                if digit == 0 && coeff.is_empty() && digits_before_dot < 0 {
                    offset += 1;
                    len -= 1;
                } else {
                    // Check capacity before pushing to avoid ArrayVec panic
                    if coeff.len() as u32 == estimated_max_precision {
                        maybe_round = true;
                        break;
                    }
                    coeff.push(digit);
                    offset += 1;
                    len -= 1;
                }
            }
            b'a'..=b'z' => {
                if b > max_alpha_lower {
                    return Err(crate::Error::InvalidCharacter);
                }
                saw_digit = true;
                if coeff.len() as u32 == estimated_max_precision {
                    maybe_round = true;
                    break;
                }
                coeff.push(u32::from(b - b'a') + 10);
                offset += 1;
                len -= 1;
            }
            b'A'..=b'Z' => {
                if b > max_alpha_upper {
                    return Err(crate::Error::InvalidCharacter);
                }
                saw_digit = true;
                if coeff.len() as u32 == estimated_max_precision {
                    maybe_round = true;
                    break;
                }
                coeff.push(u32::from(b - b'A') + 10);
                offset += 1;
                len -= 1;
            }
            b'.' => {
                if digits_before_dot >= 0 {
                    return Err(crate::Error::DuplicatedDecimalPoint);
                }
                digits_before_dot = coeff.len() as i32;
                offset += 1;
                len -= 1;
            }
            b'_' => {
                // Must start with a number...
                if coeff.is_empty() {
                    return Err(crate::Error::InvalidLeadingChar);
                }
                offset += 1;
                len -= 1;
            }
            _ => return Err(crate::Error::InvalidCharacter),
        }
    }

    // If we exited before the end of the string then do some rounding if necessary
    if maybe_round && offset < bytes.len() {
        // Discarding integer digits changes the magnitude rather than reducing precision.
        if digits_before_dot < 0 {
            return Err(crate::Error::ExceedsMaximumPossibleValue);
        }
        let next_byte = bytes[offset];
        let digit = match next_byte {
            b'0'..=b'9' => {
                if next_byte > max_n {
                    return Err(crate::Error::InvalidCharacter);
                }
                u32::from(next_byte - b'0')
            }
            b'a'..=b'z' => {
                if next_byte > max_alpha_lower {
                    return Err(crate::Error::InvalidCharacter);
                }
                u32::from(next_byte - b'a') + 10
            }
            b'A'..=b'Z' => {
                if next_byte > max_alpha_upper {
                    return Err(crate::Error::InvalidCharacter);
                }
                u32::from(next_byte - b'A') + 10
            }
            b'_' => 0,
            b'.' => {
                // Still an error if we have a second dp
                if digits_before_dot >= 0 {
                    return Err(Error::DuplicatedDecimalPoint);
                }
                0
            }
            _ => return Err(crate::Error::InvalidCharacter),
        };

        // Round at midpoint
        let midpoint = radix.div_ceil(2);
        if digit >= midpoint {
            let mut index = coeff.len() - 1;
            loop {
                let new_digit = coeff[index] + 1;
                if new_digit <= 9 {
                    coeff[index] = new_digit;
                    break;
                } else {
                    coeff[index] = 0;
                    if index == 0 {
                        coeff.insert(0, 1u32);
                        digits_before_dot += 1;
                        coeff.pop();
                        break;
                    }
                }
                index -= 1;
            }
        }
    }

    // here when no characters left
    if coeff.is_empty() {
        if !saw_digit {
            return Err(crate::Error::NoDigits);
        }
        // All integer digits were leading zeros; the value is zero
        coeff.push(0);
    }

    let mut scale = if digits_before_dot >= 0 {
        coeff
            .len()
            .checked_sub(digits_before_dot as usize)
            .ok_or(crate::Error::ExceedsMaximumPossibleValue)? as u32
    } else {
        0
    };

    // Guard against scale exceeding MAX_SCALE to avoid assert panic in from_parts
    if scale > MAX_SCALE as u32 {
        return Err(crate::Error::ScaleExceedsMaximumPrecision(scale));
    }

    // Parse this using specified radix
    let mut data = [0u32, 0u32, 0u32];
    let mut tmp = [0u32, 0u32, 0u32];
    let len = coeff.len();
    for (i, digit) in coeff.iter().enumerate() {
        // If the data is going to overflow then we should go into recovery mode
        tmp[0] = data[0];
        tmp[1] = data[1];
        tmp[2] = data[2];
        let overflow = mul_by_u32(&mut tmp, radix);
        if overflow > 0 {
            // This means that we have more data to process, that we're not sure what to do with.
            // This may or may not be an issue - depending on whether we're past a decimal point
            // or not.
            if (i as i32) < digits_before_dot && i + 1 < len {
                return Err(crate::Error::ExceedsMaximumPossibleValue);
            }

            if *digit >= 5 {
                let carry = add_one_internal(&mut data);
                if carry > 0 {
                    // Highly unlikely scenario which is more indicative of a bug
                    return Err(crate::Error::ExceedsMaximumPossibleValue);
                }
            }
            // We're also one less digit so reduce the scale
            let diff = (len - i) as u32;
            if diff > scale {
                return Err(crate::Error::ExceedsMaximumPossibleValue);
            }
            scale -= diff;
            break;
        } else {
            data[0] = tmp[0];
            data[1] = tmp[1];
            data[2] = tmp[2];
            let carry = add_by_internal_flattened(&mut data, *digit);
            if carry > 0 {
                // Highly unlikely scenario which is more indicative of a bug
                return Err(crate::Error::ExceedsMaximumPossibleValue);
            }
        }
    }

    Ok(Decimal::from_parts(data[0], data[1], data[2], negative, scale))
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::Decimal;
    use arrayvec::ArrayString;
    use core::{fmt::Write, str::FromStr};

    /// `to_str_internal` as it was before digits were written more than one per 96 bit division,
    /// with room for every output, to check the new implementation against.
    fn to_str_reference(
        value: &Decimal,
        append_sign: bool,
        precision: Option<usize>,
    ) -> (ArrayString<64>, Option<usize>) {
        let scale = value.scale() as usize;
        let mut chars = ArrayVec::<_, MAX_STR_BUFFER_SIZE>::new();
        let mut working = value.mantissa_array3();
        while !is_all_zero(&working) {
            let remainder = div_by_u32(&mut working, 10u32);
            chars.push(char::from(b'0' + remainder as u8));
        }
        while scale > chars.len() {
            chars.push('0');
        }
        let (prec, additional) = match precision {
            Some(prec) => {
                let max: usize = MAX_SCALE.into();
                if prec > max {
                    (max, Some(prec - max))
                } else {
                    (prec, None)
                }
            }
            None => (scale, None),
        };
        let len = chars.len();
        let whole_len = len - scale;
        let mut rep = ArrayString::new();
        let empty_len = if append_sign && value.is_sign_negative() {
            rep.push('-');
            1
        } else {
            0
        };
        for i in 0..whole_len + prec {
            if i == len - scale {
                if i == 0 {
                    rep.push('0');
                }
                rep.push('.');
            }
            if i >= len {
                rep.push('0');
            } else {
                rep.push(chars[len - i - 1]);
            }
        }
        if rep.len() == empty_len {
            rep.push('0');
        }
        (rep, additional)
    }

    fn decimal(mantissa: u128, negative: bool, scale: u32) -> Decimal {
        Decimal::from_parts(
            mantissa as u32,
            (mantissa >> 32) as u32,
            (mantissa >> 64) as u32,
            negative,
            scale,
        )
    }

    /// Checks that both implementations write the same, unless the output does not fit the
    /// buffer, which panics in both.
    fn assert_same_as_reference(value: Decimal, append_sign: bool, precision: Option<usize>) {
        let expected = to_str_reference(&value, append_sign, precision);
        if expected.0.len() > MAX_STR_BUFFER_SIZE {
            return;
        }
        let actual = to_str_internal(&value, append_sign, precision);
        assert_eq!(
            (expected.0.as_str(), expected.1),
            (actual.0.as_str(), actual.1),
            "{:?} {append_sign} {precision:?}",
            value.unpack()
        );
    }

    /// Mantissas at the edges of the paths of `write_mantissa_digits`: the number of digits, the
    /// limbs, and the 64 bit boundary below which the 96 bit division is no longer used.
    fn edge_mantissas() -> impl Iterator<Item = u128> {
        let max = (1u128 << 96) - 1;
        let powers_of_10 = (0..=28).map(|n| 10u128.pow(n));
        let powers_of_2 = (0..96).map(|n| 1u128 << n);
        let chunks = [
            // a chunk of nine digits which is all zeros, or has leading zeros
            (1u128 << 64) * 1_000_000_000,
            (1u128 << 64) * 1_000_000_000 + 5,
            (1u128 << 64) * 1_000_000_000 + 99_999_999,
            (1u128 << 64) * 1_000_000_000_000_000_000,
            u128::from(u64::MAX) * 1_000_000_000 + 1,
        ];
        powers_of_10
            .chain(powers_of_2)
            .flat_map(|it| [it - 1, it, it + 1])
            .chain(chunks)
            .chain([0, 99, 100, 101, u128::from(u64::MAX), max - 1, max])
            .filter(move |it| *it <= max)
    }

    #[test]
    fn digits_are_those_of_the_reference_at_the_edges() {
        let precisions = core::iter::once(None).chain((0..=31).map(Some));
        for mantissa in edge_mantissas() {
            for scale in 0..=u32::from(MAX_SCALE) {
                for negative in [false, true] {
                    let value = decimal(mantissa, negative, scale);
                    for precision in precisions.clone() {
                        for append_sign in [false, true] {
                            assert_same_as_reference(value, append_sign, precision);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn digits_are_those_of_the_reference_for_random_values() {
        // xorshift, seeded so that a failure can be reproduced
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..200_000 {
            let bits = next() % 96 + 1;
            let mantissa = ((u128::from(next()) << 64) | u128::from(next())) & ((1u128 << bits) - 1);
            let random = next();
            let scale = (random % 29) as u32;
            let precision = match (random >> 8) % 33 {
                32 => None,
                it => Some(it as usize),
            };
            let value = decimal(mantissa, random & (1 << 16) != 0, scale);
            assert_same_as_reference(value, random & (1 << 17) != 0, precision);
        }
    }

    #[test]
    fn display_does_not_overflow_max_capacity() {
        let num = Decimal::from_str("1.2").unwrap();
        let mut buffer = ArrayString::<64>::new();
        buffer.write_fmt(format_args!("{num:.31}")).unwrap();
        assert_eq!("1.2000000000000000000000000000000", buffer.as_str());
    }

    #[test]
    fn from_str_rounding_0() {
        assert_eq!(
            parse_str_radix_10("1.234").unwrap().unpack(),
            Decimal::new(1234, 3).unpack()
        );
    }

    #[test]
    fn from_str_rounding_1() {
        assert_eq!(
            parse_str_radix_10("11111_11111_11111.11111_11111_11111")
                .unwrap()
                .unpack(),
            Decimal::from_i128_with_scale(11_111_111_111_111_111_111_111_111_111, 14).unpack()
        );
    }

    #[test]
    fn from_str_rounding_2() {
        assert_eq!(
            parse_str_radix_10("11111_11111_11111.11111_11111_11115")
                .unwrap()
                .unpack(),
            Decimal::from_i128_with_scale(11_111_111_111_111_111_111_111_111_112, 14).unpack()
        );
    }

    #[test]
    fn from_str_rounding_3() {
        assert_eq!(
            parse_str_radix_10("11111_11111_11111.11111_11111_11195")
                .unwrap()
                .unpack(),
            Decimal::from_i128_with_scale(1_111_111_111_111_111_111_111_111_1120, 14).unpack() // was Decimal::from_i128_with_scale(1_111_111_111_111_111_111_111_111_112, 13)
        );
    }

    #[test]
    fn from_str_rounding_4() {
        assert_eq!(
            parse_str_radix_10("99999_99999_99999.99999_99999_99995")
                .unwrap()
                .unpack(),
            Decimal::from_i128_with_scale(10_000_000_000_000_000_000_000_000_000, 13).unpack() // was Decimal::from_i128_with_scale(1_000_000_000_000_000_000_000_000_000, 12)
        );
    }

    #[test]
    fn from_str_no_rounding_0() {
        assert_eq!(
            parse_str_radix_10_exact("1.234").unwrap().unpack(),
            Decimal::new(1234, 3).unpack()
        );
    }

    #[test]
    fn from_str_no_rounding_1() {
        assert_eq!(
            parse_str_radix_10_exact("11111_11111_11111.11111_11111_11111"),
            Err(Error::Underflow)
        );
    }

    #[test]
    fn from_str_no_rounding_2() {
        assert_eq!(
            parse_str_radix_10_exact("11111_11111_11111.11111_11111_11115"),
            Err(Error::Underflow)
        );
    }

    #[test]
    fn from_str_no_rounding_3() {
        assert_eq!(
            parse_str_radix_10_exact("11111_11111_11111.11111_11111_11195"),
            Err(Error::Underflow)
        );
    }

    #[test]
    fn from_str_no_rounding_4() {
        assert_eq!(
            parse_str_radix_10_exact("99999_99999_99999.99999_99999_99995"),
            Err(Error::Underflow)
        );
    }

    #[test]
    fn from_str_many_pointless_chars() {
        assert_eq!(
            parse_str_radix_10("00________________________________________________________________001.1")
                .unwrap()
                .unpack(),
            Decimal::from_i128_with_scale(11, 1).unpack()
        );
    }

    #[test]
    fn from_str_leading_0s_1() {
        assert_eq!(
            parse_str_radix_10("00001.1").unwrap().unpack(),
            Decimal::from_i128_with_scale(11, 1).unpack()
        );
    }

    #[test]
    fn from_str_leading_0s_2() {
        assert_eq!(
            parse_str_radix_10("00000_00000_00000_00000_00001.00001")
                .unwrap()
                .unpack(),
            Decimal::from_i128_with_scale(100001, 5).unpack()
        );
    }

    #[test]
    fn from_str_leading_0s_3() {
        assert_eq!(
            parse_str_radix_10("0.00000_00000_00000_00000_00000_00100")
                .unwrap()
                .unpack(),
            Decimal::from_i128_with_scale(1, 28).unpack()
        );
    }

    #[test]
    fn from_str_trailing_0s_1() {
        assert_eq!(
            parse_str_radix_10("0.00001_00000_00000").unwrap().unpack(),
            Decimal::from_i128_with_scale(10_000_000_000, 15).unpack()
        );
    }

    #[test]
    fn from_str_trailing_0s_2() {
        assert_eq!(
            parse_str_radix_10("0.00001_00000_00000_00000_00000_00000")
                .unwrap()
                .unpack(),
            Decimal::from_i128_with_scale(100_000_000_000_000_000_000_000, 28).unpack()
        );
    }

    #[test]
    fn from_str_overflow_1() {
        assert_eq!(
            parse_str_radix_10("99999_99999_99999_99999_99999_99999.99999"),
            // The original implementation returned
            //              Ok(10000_00000_00000_00000_00000_0000)
            // Which is a bug!
            Err(crate::Error::ExceedsMaximumPossibleValue)
        );
    }

    #[test]
    fn from_str_overflow_2() {
        assert!(
            parse_str_radix_10("99999_99999_99999_99999_99999_11111.11111").is_err(),
            // The original implementation is 'overflow from scale mismatch'
            // but we got rid of that now
        );
    }

    #[test]
    fn from_str_overflow_3() {
        assert!(
            parse_str_radix_10("99999_99999_99999_99999_99999_99994").is_err() // We could not get into 'overflow when rounding' or 'overflow from carry'
                                                                               // in the original implementation because the rounding logic before prevented it
        );
    }

    #[test]
    fn from_str_overflow_4() {
        assert_eq!(
            // This does not overflow, moving the decimal point 1 more step would result in
            // 'overflow from too many digits'
            parse_str_radix_10("99999_99999_99999_99999_99999_999.99")
                .unwrap()
                .unpack(),
            Decimal::from_i128_with_scale(10_000_000_000_000_000_000_000_000_000, 0).unpack()
        );
    }

    #[test]
    fn from_str_mantissa_overflow_1() {
        // reminder:
        assert_eq!(OVERFLOW_U96, 79_228_162_514_264_337_593_543_950_336);
        assert_eq!(
            parse_str_radix_10("79_228_162_514_264_337_593_543_950_33.56")
                .unwrap()
                .unpack(),
            Decimal::from_i128_with_scale(79_228_162_514_264_337_593_543_950_34, 0).unpack()
        );
        // This is a mantissa of OVERFLOW_U96 - 1 just before reaching the last digit.
        // Previously, this would return Err("overflow from mantissa after rounding")
        // instead of successfully rounding.
    }

    #[test]
    fn from_str_mantissa_overflow_2() {
        assert_eq!(
            parse_str_radix_10("79_228_162_514_264_337_593_543_950_335.6"),
            Err(crate::Error::ExceedsMaximumPossibleValue)
        );
        // this case wants to round to 79_228_162_514_264_337_593_543_950_340.
        // (79_228_162_514_264_337_593_543_950_336 is OVERFLOW_U96 and too large
        // to fit in 96 bits) which is also too large for the mantissa so fails.
    }

    #[test]
    fn from_str_mantissa_overflow_3() {
        // this hits the other avoidable overflow case in maybe_round
        assert_eq!(
            parse_str_radix_10("7.92281625142643375935439503356").unwrap().unpack(),
            Decimal::from_i128_with_scale(79_228_162_514_264_337_593_543_950_34, 27).unpack()
        );
    }

    #[test]
    fn from_str_mantissa_overflow_4() {
        // Same test as above, however with underscores. This causes issues.
        assert_eq!(
            parse_str_radix_10("7.9_228_162_514_264_337_593_543_950_335_6")
                .unwrap()
                .unpack(),
            Decimal::from_i128_with_scale(79_228_162_514_264_337_593_543_950_34, 27).unpack()
        );
    }

    #[test]
    fn invalid_input_1() {
        assert_eq!(
            parse_str_radix_10("1.0000000000000000000000000000.5"),
            Err(crate::Error::DuplicatedDecimalPoint)
        );
    }

    #[test]
    fn invalid_input_2() {
        assert_eq!(parse_str_radix_10("1.0.5"), Err(crate::Error::DuplicatedDecimalPoint));
    }

    #[test]
    fn trailing_garbage_after_rounding_position_is_invalid_character() {
        // 28 fractional digits → rounding position; "zzz" must not be silently dropped
        assert_eq!(
            parse_str_radix_10("1.00000000000000000000000000005zzz"),
            Err(crate::Error::InvalidCharacter)
        );
    }

    #[test]
    fn trailing_garbage_after_rounding_position_large_integer() {
        // rounding on a large integer (near MAX); "zzz" must not be silently dropped
        assert_eq!(
            parse_str_radix_10("79228162514264337593543950335.4zzz"),
            Err(crate::Error::InvalidCharacter)
        );
    }

    #[test]
    fn second_decimal_point_after_rounding_position_is_error() {
        // duplicate decimal point hidden past the rounding position must be caught
        assert_eq!(
            parse_str_radix_10("1.00000000000000000000000000005.5"),
            Err(crate::Error::DuplicatedDecimalPoint)
        );
    }
    #[test]
    fn from_str_radix_36_does_not_panic_on_rounding_carry() {
        let result = Decimal::from_str_radix("zzzzzzzzzzzzzzzzzzz.zzzzzzzzzzzzzzzzzzz", 36);

        assert_eq!(result, Err(Error::ExceedsMaximumPossibleValue));
    }

    #[test]
    fn character_at_rounding_position() {
        let tests = [
            // digit is at the rounding position
            (
                "1.000_000_000_000_000_000_000_000_000_04",
                Ok(Decimal::from_i128_with_scale(
                    1_000_000_000_000_000_000_000_000_000_0,
                    28,
                )),
            ),
            (
                "1.000_000_000_000_000_000_000_000_000_06",
                Ok(Decimal::from_i128_with_scale(
                    1_000_000_000_000_000_000_000_000_000_1,
                    28,
                )),
            ),
            // Decimal point is at the rounding position
            (
                "1_000_000_000_000_000_000_000_000_000_0.4",
                Ok(Decimal::from_i128_with_scale(
                    1_000_000_000_000_000_000_000_000_000_0,
                    0,
                )),
            ),
            (
                "1_000_000_000_000_000_000_000_000_000_0.6",
                Ok(Decimal::from_i128_with_scale(
                    1_000_000_000_000_000_000_000_000_000_1,
                    0,
                )),
            ),
            // Placeholder is at the rounding position
            (
                "1.000_000_000_000_000_000_000_000_000_0_4",
                Ok(Decimal::from_i128_with_scale(
                    1_000_000_000_000_000_000_000_000_000_0,
                    28,
                )),
            ),
            (
                "1.000_000_000_000_000_000_000_000_000_0_6",
                Ok(Decimal::from_i128_with_scale(
                    1_000_000_000_000_000_000_000_000_000_1,
                    28,
                )),
            ),
            // Multiple placeholders at rounding position
            (
                "1.000_000_000_000_000_000_000_000_000_0__4",
                Ok(Decimal::from_i128_with_scale(
                    1_000_000_000_000_000_000_000_000_000_0,
                    28,
                )),
            ),
            (
                "1.000_000_000_000_000_000_000_000_000_0__6",
                Ok(Decimal::from_i128_with_scale(
                    1_000_000_000_000_000_000_000_000_000_1,
                    28,
                )),
            ),
            (
                "1.234567890123456789012345678_9",
                Ok(Decimal::from_i128_with_scale(12345678901234567890123456789, 28)),
            ),
            (
                "0.234567890123456789012345678_9",
                Ok(Decimal::from_i128_with_scale(2345678901234567890123456789, 28)),
            ),
            (
                "0.1234567890123456789012345678_9",
                Ok(Decimal::from_i128_with_scale(1234567890123456789012345679, 28)),
            ),
            (
                "0.1234567890123456789012345678_4",
                Ok(Decimal::from_i128_with_scale(1234567890123456789012345678, 28)),
            ),
        ];

        for (input, expected) in tests.iter() {
            assert_eq!(parse_str_radix_10(input), *expected, "Test input {}", input);
        }
    }

    #[test]
    fn from_str_edge_cases_1() {
        assert_eq!(parse_str_radix_10(""), Err(crate::Error::EmptyData));
    }

    #[test]
    fn from_str_edge_cases_2() {
        assert_eq!(parse_str_radix_10("0.1."), Err(crate::Error::DuplicatedDecimalPoint));
    }

    #[test]
    fn from_str_edge_cases_3() {
        assert_eq!(parse_str_radix_10("_"), Err(crate::Error::InvalidLeadingChar));
    }

    #[test]
    fn from_str_edge_cases_4() {
        assert_eq!(parse_str_radix_10("1?2"), Err(crate::Error::InvalidCharacter));
    }

    #[test]
    fn from_str_edge_cases_5() {
        assert_eq!(parse_str_radix_10("."), Err(crate::Error::NoDigits));
    }

    #[test]
    fn from_str_edge_cases_6() {
        // Decimal::MAX + 0.99999
        assert_eq!(
            parse_str_radix_10("79_228_162_514_264_337_593_543_950_335.99999"),
            Err(crate::Error::ExceedsMaximumPossibleValue)
        );
    }

    #[test]
    fn to_scientific_0() {
        #[cfg(not(feature = "std"))]
        use alloc::format;

        let dec_zero = format!("{:e}", Decimal::ZERO);
        let int_zero = format!("{:e}", 0_u32);
        assert_eq!(dec_zero, int_zero);
        assert_eq!(
            Decimal::from_scientific_exact(&dec_zero)
                .unwrap_or_else(|e| panic!("Can't parse {dec_zero} into Decimal: {e:?}")),
            Decimal::ZERO
        );
        assert_eq!(dec_zero, "0e0");
    }
}
