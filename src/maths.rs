use crate::ops::wide::DecWide;
use crate::prelude::*;
use num_traits::pow::Pow;

// Approximation of 1/ln(10) = 0.4342944819032518276511289189
const LN10_INVERSE: Decimal = Decimal::from_parts_raw(1763037029, 1670682625, 235431510, 1835008);
// PI / 8
const EIGHTH_PI: Decimal = Decimal::from_parts_raw(2822163429, 3244459792, 212882598, 1835008);

// Table representing {index}! — used in tests to verify factorial values.
#[cfg(test)]
const FACTORIAL: [Decimal; 28] = [
    Decimal::from_parts(1, 0, 0, false, 0),
    Decimal::from_parts(1, 0, 0, false, 0),
    Decimal::from_parts(2, 0, 0, false, 0),
    Decimal::from_parts(6, 0, 0, false, 0),
    Decimal::from_parts(24, 0, 0, false, 0),
    // 5!
    Decimal::from_parts(120, 0, 0, false, 0),
    Decimal::from_parts(720, 0, 0, false, 0),
    Decimal::from_parts(5040, 0, 0, false, 0),
    Decimal::from_parts(40320, 0, 0, false, 0),
    Decimal::from_parts(362880, 0, 0, false, 0),
    // 10!
    Decimal::from_parts(3628800, 0, 0, false, 0),
    Decimal::from_parts(39916800, 0, 0, false, 0),
    Decimal::from_parts(479001600, 0, 0, false, 0),
    Decimal::from_parts(1932053504, 1, 0, false, 0),
    Decimal::from_parts(1278945280, 20, 0, false, 0),
    // 15!
    Decimal::from_parts(2004310016, 304, 0, false, 0),
    Decimal::from_parts(2004189184, 4871, 0, false, 0),
    Decimal::from_parts(4006445056, 82814, 0, false, 0),
    Decimal::from_parts(3396534272, 1490668, 0, false, 0),
    Decimal::from_parts(109641728, 28322707, 0, false, 0),
    // 20!
    Decimal::from_parts(2192834560, 566454140, 0, false, 0),
    Decimal::from_parts(3099852800, 3305602358, 2, false, 0),
    Decimal::from_parts(3772252160, 4003775155, 60, false, 0),
    Decimal::from_parts(862453760, 1892515369, 1401, false, 0),
    Decimal::from_parts(3519021056, 2470695900, 33634, false, 0),
    // 25!
    Decimal::from_parts(2076180480, 1637855376, 840864, false, 0),
    Decimal::from_parts(2441084928, 3929534124, 21862473, false, 0),
    Decimal::from_parts(1484783616, 3018206259, 590286795, false, 0),
];

/// Trait exposing various mathematical operations that can be applied using a Decimal. This is only
/// present when the `maths` feature has been enabled, e.g. by adding the crate with
/// `cargo add rust_decimal --features maths` and importing in your Rust file with `use rust_decimal::MathematicalOps;`
pub trait MathematicalOps {
    /// The exponential function, e<sup>x</sup>.
    ///
    /// # Panics
    ///
    /// Panics if the result overflows, or if `self` is so negative that the result underflows.
    /// Use [`checked_exp`](MathematicalOps::checked_exp) to handle these cases.
    fn exp(&self) -> Decimal;

    /// The exponential function, e<sup>x</sup>. Returns `None` if the result overflows, or if
    /// `self` is so negative that the result underflows.
    fn checked_exp(&self) -> Option<Decimal>;

    /// Estimates e<sup>x</sup>, using `tolerance` as a hint for when to stop calculating. A larger
    /// tolerance may stop sooner, at the cost of accuracy. It is not a bound on the error: see
    /// [`checked_exp_with_tolerance`](MathematicalOps::checked_exp_with_tolerance) for details.
    ///
    /// # Panics
    ///
    /// Panics if the calculation for exp(|x|) overflows, including when `self` is very negative.
    /// Use [`checked_exp_with_tolerance`](MathematicalOps::checked_exp_with_tolerance) to handle
    /// these cases.
    fn exp_with_tolerance(&self, tolerance: Decimal) -> Decimal;

    /// Estimates e<sup>x</sup>, returning `None` if the calculation for exp(|x|) overflows.
    ///
    /// `tolerance` is a hint for when to stop calculating, not a guaranteed error bound. The
    /// stopping rule below describes the current implementation and may change.
    ///
    /// For positive `x`, the series starts at `1 + x`. After adding each subsequent term,
    /// the calculation stops if that term is at most `tolerance` or the iteration limit is
    /// reached. A smaller tolerance can include more terms, but the absolute error can
    /// exceed the tolerance, for example when a large tolerance stops the series while its
    /// terms are still growing, or because of rounding when the result is large. For negative
    /// `x`, the method takes the reciprocal of the positive estimate obtained with the same
    /// tolerance.
    ///
    /// ```
    /// # use rust_decimal_macros::dec;
    /// use rust_decimal::MathematicalOps;
    ///
    /// let tolerance = dec!(0.0000002);
    /// let estimate = dec!(4).checked_exp_with_tolerance(tolerance).unwrap();
    /// assert_eq!(estimate.round_dp(6), dec!(54.598150));
    /// ```
    fn checked_exp_with_tolerance(&self, tolerance: Decimal) -> Option<Decimal>;

    /// Raise self to the given integer exponent: x<sup>y</sup>
    fn powi(&self, exp: i64) -> Decimal;

    /// Raise self to the given integer exponent x<sup>y</sup> returning `None` on overflow.
    fn checked_powi(&self, exp: i64) -> Option<Decimal>;

    /// Raise self to the given unsigned integer exponent: x<sup>y</sup>
    fn powu(&self, exp: u64) -> Decimal;

    /// Raise self to the given unsigned integer exponent x<sup>y</sup> returning `None` on overflow.
    fn checked_powu(&self, exp: u64) -> Option<Decimal>;

    /// Raise self to the given floating point exponent: x<sup>y</sup>
    fn powf(&self, exp: f64) -> Decimal;

    /// Raise self to the given floating point exponent x<sup>y</sup> returning `None` on overflow.
    fn checked_powf(&self, exp: f64) -> Option<Decimal>;

    /// Raise self to the given Decimal exponent: x<sup>y</sup>. If `exp` is not whole then the approximation
    /// e<sup>y*ln(x)</sup> is used, which requires a positive base.
    fn powd(&self, exp: Decimal) -> Decimal;

    /// Raise self to the given Decimal exponent x<sup>y</sup> returning `None` on overflow,
    /// for zero raised to a negative exponent, or for a negative base and a non-whole exponent.
    /// If `exp` is not whole then the approximation e<sup>y*ln(x)</sup> is used.
    fn checked_powd(&self, exp: Decimal) -> Option<Decimal>;

    /// The square root of a Decimal. Uses a standard Babylonian method.
    fn sqrt(&self) -> Option<Decimal>;

    /// Calculates the natural logarithm of a Decimal.
    ///
    /// # Panics
    ///
    /// Panics for negative numbers or zero, unless the `maths-nopanic` feature is enabled, in
    /// which case it returns zero. Use [`checked_ln`](MathematicalOps::checked_ln) to handle
    /// these cases.
    fn ln(&self) -> Decimal;

    /// Calculates the natural logarithm of a Decimal. Returns `None` for negative numbers or zero.
    fn checked_ln(&self) -> Option<Decimal>;

    /// Calculates the base 10 logarithm of a specified Decimal number.
    fn log10(&self) -> Decimal;

    /// Calculates the checked base 10 logarithm of a specified Decimal number.
    /// Returns `None` for negative numbers or zero.
    fn checked_log10(&self) -> Option<Decimal>;

    /// Abramowitz Approximation of Error Function from [wikipedia](https://en.wikipedia.org/wiki/Error_function#Numerical_approximations)
    fn erf(&self) -> Decimal;

    /// The Cumulative distribution function for a Normal distribution
    fn norm_cdf(&self) -> Decimal;

    /// The Probability density function for a Normal distribution.
    fn norm_pdf(&self) -> Decimal;

    /// The Probability density function for a Normal distribution returning `None` on overflow.
    fn checked_norm_pdf(&self) -> Option<Decimal>;

    /// Computes the sine of a number (in radians).
    /// Panics upon overflow.
    fn sin(&self) -> Decimal;

    /// Computes the checked sine of a number (in radians).
    fn checked_sin(&self) -> Option<Decimal>;

    /// Computes the cosine of a number (in radians).
    /// Panics upon overflow.
    fn cos(&self) -> Decimal;

    /// Computes the checked cosine of a number (in radians).
    fn checked_cos(&self) -> Option<Decimal>;

    /// Computes the tangent of a number (in radians).
    /// Panics upon overflow or upon approaching a limit.
    fn tan(&self) -> Decimal;

    /// Computes the checked tangent of a number (in radians).
    /// Returns None on limit.
    fn checked_tan(&self) -> Option<Decimal>;
}

/// Abramowitz & Stegun approximation of `erf(x)` for `x >= 0`, returning `None` if an
/// intermediate value overflows.
fn erf_positive(x: &Decimal) -> Option<Decimal> {
    let one = Decimal::ONE;

    let xa1 = x.checked_mul(Decimal::from_parts(705230784, 0, 0, false, 10))?;
    let xa2 = x
        .checked_powi(2)?
        .checked_mul(Decimal::from_parts(422820123, 0, 0, false, 10))?;
    let xa3 = x
        .checked_powi(3)?
        .checked_mul(Decimal::from_parts(92705272, 0, 0, false, 10))?;
    let xa4 = x
        .checked_powi(4)?
        .checked_mul(Decimal::from_parts(1520143, 0, 0, false, 10))?;
    let xa5 = x
        .checked_powi(5)?
        .checked_mul(Decimal::from_parts(2765672, 0, 0, false, 10))?;
    let xa6 = x
        .checked_powi(6)?
        .checked_mul(Decimal::from_parts(430638, 0, 0, false, 10))?;

    let sum = one
        .checked_add(xa1)?
        .checked_add(xa2)?
        .checked_add(xa3)?
        .checked_add(xa4)?
        .checked_add(xa5)?
        .checked_add(xa6)?;
    one.checked_sub(one.checked_div(sum.checked_powi(16)?)?)
}

impl MathematicalOps for Decimal {
    fn exp(&self) -> Decimal {
        match self.checked_exp() {
            Some(d) => d,
            None => {
                if self.is_sign_negative() {
                    panic!("Exp underflowed")
                } else {
                    panic!("Exp overflowed")
                }
            }
        }
    }

    fn checked_exp(&self) -> Option<Decimal> {
        crate::ops::wide::exp_wide(self)
    }

    fn exp_with_tolerance(&self, tolerance: Decimal) -> Decimal {
        match self.checked_exp_with_tolerance(tolerance) {
            Some(d) => d,
            None => {
                if self.is_sign_negative() {
                    panic!("Exp underflowed")
                } else {
                    panic!("Exp overflowed")
                }
            }
        }
    }

    fn checked_exp_with_tolerance(&self, tolerance: Decimal) -> Option<Decimal> {
        if self.is_zero() {
            return Some(Decimal::ONE);
        }
        if self.is_sign_negative() {
            let mut flipped = *self;
            flipped.set_sign_positive(true);
            let exp = flipped.checked_exp_with_tolerance(tolerance)?;
            return Decimal::ONE.checked_div(exp);
        }

        // exp(x) = sum_i x^i / i!, let q_i := x^i/i!
        // Avoid computing x^i directly as it will quickly outgrow exp(x) for x > 1.
        // Instead we compute q_i = x*(x/2)*(x/3)*...*(x/i)

        let mut result = self.checked_add(Decimal::ONE)?;
        let mut term = *self;

        for i in 2..200u32 {
            let i_dec = Decimal::from_u32(i).unwrap();
            term = self.checked_mul(term.checked_div(i_dec)?)?;
            result = result.checked_add(term)?;
            if term <= tolerance {
                break;
            }
        }

        Some(result)
    }

    fn powi(&self, exp: i64) -> Decimal {
        match self.checked_powi(exp) {
            Some(result) => result,
            None => panic!("Pow overflowed"),
        }
    }

    fn checked_powi(&self, exp: i64) -> Option<Decimal> {
        // For negative exponents we change x^-y into 1 / x^y.
        // Otherwise, we calculate a standard unsigned exponent
        if exp >= 0 {
            return self.checked_powu(exp as u64);
        }

        // Get the unsigned exponent
        let exp = exp.unsigned_abs();

        // For |x| < 1, x^y loses most of its digits (or underflows to zero) before the
        // division happens. Take the reciprocal first instead: 1 / x is greater than one
        // and keeps the full precision.
        if self.abs() < Decimal::ONE {
            let pow = Decimal::ONE.checked_div(*self)?.checked_powu(exp)?;
            return Some(pow.normalize());
        }

        match self.checked_powu(exp) {
            Some(pow) => Decimal::ONE.checked_div(pow),
            // |x| > 1 here, so if x^y overflows then 1 / x^y is too small to be represented.
            None => Some(Decimal::ZERO),
        }
    }

    fn powu(&self, exp: u64) -> Decimal {
        match self.checked_powu(exp) {
            Some(result) => result,
            None => panic!("Pow overflowed"),
        }
    }

    fn checked_powu(&self, exp: u64) -> Option<Decimal> {
        crate::ops::wide::powu_wide(self, exp)
    }

    fn powf(&self, exp: f64) -> Decimal {
        match self.checked_powf(exp) {
            Some(result) => result,
            None => panic!("Pow overflowed"),
        }
    }

    fn checked_powf(&self, exp: f64) -> Option<Decimal> {
        let exp = Decimal::from_f64(exp)?;
        self.checked_powd(exp)
    }

    fn powd(&self, exp: Decimal) -> Decimal {
        match self.checked_powd(exp) {
            Some(result) => result,
            None => panic!("Pow overflowed"),
        }
    }

    fn checked_powd(&self, exp: Decimal) -> Option<Decimal> {
        if exp.is_zero() {
            return Some(Decimal::ONE);
        }
        if self.is_zero() {
            return if exp.is_sign_negative() {
                None
            } else {
                Some(Decimal::ZERO)
            };
        }
        if self.is_one() {
            return Some(Decimal::ONE);
        }
        if exp.is_one() {
            return Some(*self);
        }

        // If the scale is 0 then it's a trivial calculation
        let exp = exp.normalize();
        if exp.scale() == 0 {
            return if exp.is_sign_negative() {
                self.checked_powi(exp.to_i64()?)
            } else {
                self.checked_powu(exp.to_u64()?)
            };
        }

        // We do some approximations since we've got a decimal exponent.
        // For positive bases: a^b = exp(b*ln(a))
        let e = self.checked_ln()?.checked_mul(exp)?;
        e.checked_exp()
    }

    fn sqrt(&self) -> Option<Decimal> {
        if self.is_zero() {
            return Some(Decimal::ZERO);
        }

        if self.is_sign_negative() {
            return None;
        }

        // Start with an arbitrary number as the first guess
        let mut result = self / Decimal::TWO;
        // Too small to represent, so we start with self
        // Future iterations could actually avoid using a decimal altogether and use a buffered
        // vector, only combining back into a decimal on return
        if result.is_zero() {
            result = *self;
        }
        let mut previous = None;
        let mut circuit_breaker = 0;
        loop {
            circuit_breaker += 1;
            assert!(circuit_breaker < 1000, "sqrt circuit breaker");

            let next = (result + self / result) / Decimal::TWO;
            if next == result {
                // Rounding in the division above can let the iteration settle on a fixed
                // point one unit in the last place away from the closest representable
                // root, so compare the estimate against its immediate neighbors.
                return Some(closest_root_with_all_digits(next, self));
            }
            if let Some(last) = previous {
                // Match value and scale: rounding depends on the estimate's representation.
                if next == last && next.scale() == last.scale() {
                    let (low, high) = if next < result { (next, result) } else { (result, next) };
                    let closest = closest_candidate([&low, &high].into_iter(), self)
                        .copied()
                        .unwrap_or(low);
                    return Some(closest_root_with_all_digits(closest, self));
                }
            }
            previous = Some(result);
            result = next;
        }
    }

    #[cfg(feature = "maths-nopanic")]
    fn ln(&self) -> Decimal {
        match self.checked_ln() {
            Some(result) => result,
            None => Decimal::ZERO,
        }
    }

    #[cfg(not(feature = "maths-nopanic"))]
    fn ln(&self) -> Decimal {
        match self.checked_ln() {
            Some(result) => result,
            None => {
                if self.is_zero() {
                    panic!("Unable to calculate ln for zero")
                } else if self.is_sign_negative() {
                    panic!("Unable to calculate ln for negative numbers")
                } else {
                    panic!("Calculation of ln failed for unknown reasons")
                }
            }
        }
    }

    fn checked_ln(&self) -> Option<Decimal> {
        crate::ops::wide::ln_wide(self)
    }

    #[cfg(feature = "maths-nopanic")]
    fn log10(&self) -> Decimal {
        match self.checked_log10() {
            Some(result) => result,
            None => Decimal::ZERO,
        }
    }

    #[cfg(not(feature = "maths-nopanic"))]
    fn log10(&self) -> Decimal {
        match self.checked_log10() {
            Some(result) => result,
            None => {
                if self.is_zero() {
                    panic!("Unable to calculate log10 for zero")
                } else if self.is_sign_negative() {
                    panic!("Unable to calculate log10 for negative numbers")
                } else {
                    panic!("Calculation of log10 failed for unknown reasons")
                }
            }
        }
    }

    fn checked_log10(&self) -> Option<Decimal> {
        use crate::ops::array::{div_by_u32, is_all_zero};
        // Early exits
        if self.is_sign_negative() || self.is_zero() {
            return None;
        }
        if self.is_one() {
            return Some(Decimal::ZERO);
        }

        // This uses a very basic method for calculating log10. We know the following is true:
        //   log10(n) = ln(n) / ln(10)
        // From this we can perform some small optimizations:
        //  1. ln(10) is a constant
        //  2. Multiplication is faster than division, so we can pre-calculate the constant 1/ln(10)
        // This allows us to then simplify log10(n) to:
        //   log10(n) = C * ln(n)

        // Before doing all of this however, we see if there are simple calculations to be made.
        let scale = self.scale();
        let mut working = self.mantissa_array3();

        // Check for scales less than 1 as an early exit
        if scale > 0 && working[2] == 0 && working[1] == 0 && working[0] == 1 {
            return Some(Decimal::from_parts(scale, 0, 0, true, 0));
        }

        // Loop for detecting bordering base 10 values
        let mut result = 0;
        let mut base10 = true;
        while !is_all_zero(&working) {
            let remainder = div_by_u32(&mut working, 10u32);
            if remainder != 0 {
                base10 = false;
                break;
            }
            result += 1;
            if working[2] == 0 && working[1] == 0 && working[0] == 1 {
                break;
            }
        }
        if base10 {
            return Some((result - scale as i32).into());
        }

        self.checked_ln().map(|result| LN10_INVERSE * result)
    }

    fn erf(&self) -> Decimal {
        if self.is_sign_positive() {
            // For large inputs an intermediate term exceeds Decimal::MAX. By then
            // 1 / sum^16 is far below the smallest representable Decimal, so the
            // result rounds to exactly 1.
            erf_positive(self).unwrap_or(Decimal::ONE)
        } else {
            -self.abs().erf()
        }
    }

    fn norm_cdf(&self) -> Decimal {
        (Decimal::ONE + (self / Decimal::from_parts(2318911239, 3292722, 0, false, 16)).erf()) / Decimal::TWO
    }

    fn norm_pdf(&self) -> Decimal {
        match self.checked_norm_pdf() {
            Some(d) => d,
            None => panic!("Norm Pdf overflowed"),
        }
    }

    fn checked_norm_pdf(&self) -> Option<Decimal> {
        let sqrt2pi = Decimal::from_parts_raw(2133383024, 2079885984, 1358845910, 1835008);
        // For large inputs x^2 overflows, and exp(-x^2 / 2) underflows; the density is then
        // (to within Decimal's precision) zero.
        let Some(square) = self.checked_powi(2) else {
            return Some(Decimal::ZERO);
        };
        let factor = (-square).checked_div(Decimal::TWO)?;
        match factor.checked_exp() {
            Some(exp) => exp.checked_div(sqrt2pi),
            None => Some(Decimal::ZERO),
        }
    }

    fn sin(&self) -> Decimal {
        match self.checked_sin() {
            Some(x) => x,
            None => panic!("Sin overflowed"),
        }
    }

    fn checked_sin(&self) -> Option<Decimal> {
        crate::ops::wide::sin_wide(self)
    }

    fn cos(&self) -> Decimal {
        match self.checked_cos() {
            Some(x) => x,
            None => panic!("Cos overflowed"),
        }
    }

    fn checked_cos(&self) -> Option<Decimal> {
        crate::ops::wide::cos_wide(self)
    }

    fn tan(&self) -> Decimal {
        match self.checked_tan() {
            Some(x) => x,
            None => panic!("Tan overflowed"),
        }
    }

    fn checked_tan(&self) -> Option<Decimal> {
        if self.is_zero() {
            return Some(Decimal::ZERO);
        }
        if self.is_sign_negative() {
            // -Tan(-x)
            return (-self).checked_tan().map(|x| -x);
        }
        if self >= &Decimal::TWO_PI {
            // Reduce large numbers early - we can do this using rem to constrain to a range
            let adjusted = self.checked_rem(Decimal::TWO_PI)?;
            return adjusted.checked_tan();
        }
        // Reduce to 0 <= x <= PI
        if self >= &Decimal::PI {
            // Tan(x-π)
            return (self - Decimal::PI).checked_tan();
        }
        // Reduce to 0 <= x <= PI/2
        if self > &Decimal::HALF_PI {
            // We can use the symmetrical function inside the first quadrant
            // e.g. tan(x) = -tan((PI/2 - x) + PI/2)
            return ((Decimal::HALF_PI - self) + Decimal::HALF_PI).checked_tan().map(|x| -x);
        }

        // It has now been reduced to 0 <= x <= PI/2. If it is >= PI/4 we can make it even smaller
        // by calculating tan(PI/2 - x) and taking the reciprocal
        if self > &Decimal::QUARTER_PI {
            return match (Decimal::HALF_PI - self).checked_tan() {
                Some(x) => Decimal::ONE.checked_div(x),
                None => None,
            };
        }

        // Due the way that tan(x) sharply tends towards infinity, we try to optimize
        // the resulting accuracy by using Trigonometric identity when > PI/8. We do this by
        // replacing the angle with one that is half as big.
        if self > &EIGHTH_PI {
            // Work out tan(x/2)
            let tan_half = (self / Decimal::TWO).checked_tan()?;
            // Work out the dividend i.e. 2tan(x/2)
            let dividend = Decimal::TWO.checked_mul(tan_half)?;

            // Work out the divisor i.e. 1 - tan^2(x/2)
            let squared = tan_half.checked_mul(tan_half)?;
            let divisor = Decimal::ONE - squared;
            // Treat this as infinity
            if divisor.is_zero() {
                return None;
            }
            return dividend.checked_div(divisor);
        }

        // Do a polynomial approximation based upon the Maclaurin series.
        // This can be simplified to something like:
        //
        // ∑(n=1,3,5,7,9)(f(n)(0)/n!)x^n
        //
        // First few expansions (which we leverage):
        // (f'(0)/1!)x^1 + (f'''(0)/3!)x^3 + (f'''''(0)/5!)x^5 + (f'''''''/7!)x^7
        //
        // x + (1/3)x^3 + (2/15)x^5 + (17/315)x^7 + (62/2835)x^9 + (1382/155925)x^11
        //
        // (Generated by https://www.wolframalpha.com/widgets/view.jsp?id=fe1ad8d4f5dbb3cb866d0c89beb527a6)
        // The more terms, the better the accuracy. This generates accuracy within approx 10^-8 for angles
        // less than PI/8.
        const SERIES: [(Decimal, u64); 6] = [
            // 1 / 3
            (Decimal::from_parts_raw(89478485, 347537611, 180700362, 1835008), 3),
            // 2 / 15
            (Decimal::from_parts_raw(894784853, 3574988881, 72280144, 1835008), 5),
            // 17 / 315
            (Decimal::from_parts_raw(905437054, 3907911371, 2925624, 1769472), 7),
            // 62 / 2835
            (Decimal::from_parts_raw(3191872741, 2108928381, 11855473, 1835008), 9),
            // 1382 / 155925
            (Decimal::from_parts_raw(3482645539, 2612995122, 4804769, 1835008), 11),
            // 21844 / 6081075
            (Decimal::from_parts_raw(4189029078, 2192791200, 1947296, 1835008), 13),
        ];
        let mut result = *self;
        for (fraction, pow) in SERIES {
            result += fraction * self.powu(pow);
        }
        Some(result)
    }
}

impl Pow<Decimal> for Decimal {
    type Output = Decimal;

    fn pow(self, rhs: Decimal) -> Self::Output {
        MathematicalOps::powd(&self, rhs)
    }
}

impl Pow<u64> for Decimal {
    type Output = Decimal;

    fn pow(self, rhs: u64) -> Self::Output {
        MathematicalOps::powu(&self, rhs)
    }
}

impl Pow<i64> for Decimal {
    type Output = Decimal;

    fn pow(self, rhs: i64) -> Self::Output {
        MathematicalOps::powi(&self, rhs)
    }
}

impl Pow<f64> for Decimal {
    type Output = Decimal;

    fn pow(self, rhs: f64) -> Self::Output {
        MathematicalOps::powf(&self, rhs)
    }
}

/// The residual |x * x - n| at 192-bit precision. Candidate roots that sit on either
/// side of the true root can have residuals too small to survive the rounding of a
/// `Decimal` multiplication, so the comparison is made wide instead.
fn sqrt_residual(x: &Decimal, n: &Decimal) -> Option<DecWide> {
    let wide = DecWide::from_decimal(x);
    let square = wide.checked_mul(&wide)?;
    let target = DecWide::from_decimal(n);
    let mut difference = square.checked_sub(&target)?;
    if difference.is_negative() {
        difference.negate();
    }
    Some(difference)
}

/// Returns the candidate with the smallest residual |x * x - n|. Ties keep the first
/// candidate. Returns `None` when no residual can be computed.
fn closest_candidate<'a, I>(candidates: I, n: &Decimal) -> Option<&'a Decimal>
where
    I: Iterator<Item = &'a Decimal>,
{
    let mut best: Option<(DecWide, &Decimal)> = None;
    for candidate in candidates {
        if let Some(residual) = sqrt_residual(candidate, n) {
            match &best {
                None => best = Some((residual, candidate)),
                Some((best_residual, _)) => {
                    if let Some(difference) = residual.checked_sub(best_residual) {
                        if difference.is_negative() {
                            best = Some((residual, candidate));
                        }
                    }
                }
            }
        }
    }
    best.map(|(_, candidate)| candidate)
}

/// Returns the representable value at the scale of `estimate` that is closest to the true root
/// of `n`. The iteration can stop more than one unit in the last place away from it, so keep
/// stepping towards the root until neither neighbor is closer.
fn closest_root(mut estimate: Decimal, n: &Decimal) -> Decimal {
    let ulp = Decimal::new(1, estimate.scale());
    loop {
        let higher = estimate.checked_add(ulp);
        let lower = estimate.checked_sub(ulp);
        let candidates = core::iter::once(&estimate).chain(higher.iter()).chain(lower.iter());
        match closest_candidate(candidates, n) {
            Some(closest) if *closest != estimate => estimate = *closest,
            _ => return estimate,
        }
    }
}

/// Returns the root of `n` correctly rounded at the largest scale that fits, or unchanged if it
/// is exact. The iteration can stop at a scale that leaves room for more digits.
fn closest_root_with_all_digits(estimate: Decimal, n: &Decimal) -> Decimal {
    let mut root = closest_root(estimate, n);
    while root.scale() < Decimal::MAX_SCALE {
        match sqrt_residual(&root, n) {
            Some(residual) if !residual.is_zero() => {}
            _ => break,
        }
        let mut finer = root;
        finer.rescale(root.scale() + 1);
        if finer.scale() == root.scale() {
            break;
        }
        root = closest_root(finer, n);
    }
    root
}

#[cfg(test)]
mod test {
    use super::*;

    #[cfg(all(not(feature = "std"), feature = "alloc"))]
    use alloc::string::ToString;

    #[test]
    fn test_factorials() {
        assert_eq!("1", FACTORIAL[0].to_string(), "0!");
        assert_eq!("1", FACTORIAL[1].to_string(), "1!");
        assert_eq!("2", FACTORIAL[2].to_string(), "2!");
        assert_eq!("6", FACTORIAL[3].to_string(), "3!");
        assert_eq!("24", FACTORIAL[4].to_string(), "4!");
        assert_eq!("120", FACTORIAL[5].to_string(), "5!");
        assert_eq!("720", FACTORIAL[6].to_string(), "6!");
        assert_eq!("5040", FACTORIAL[7].to_string(), "7!");
        assert_eq!("40320", FACTORIAL[8].to_string(), "8!");
        assert_eq!("362880", FACTORIAL[9].to_string(), "9!");
        assert_eq!("3628800", FACTORIAL[10].to_string(), "10!");
        assert_eq!("39916800", FACTORIAL[11].to_string(), "11!");
        assert_eq!("479001600", FACTORIAL[12].to_string(), "12!");
        assert_eq!("6227020800", FACTORIAL[13].to_string(), "13!");
        assert_eq!("87178291200", FACTORIAL[14].to_string(), "14!");
        assert_eq!("1307674368000", FACTORIAL[15].to_string(), "15!");
        assert_eq!("20922789888000", FACTORIAL[16].to_string(), "16!");
        assert_eq!("355687428096000", FACTORIAL[17].to_string(), "17!");
        assert_eq!("6402373705728000", FACTORIAL[18].to_string(), "18!");
        assert_eq!("121645100408832000", FACTORIAL[19].to_string(), "19!");
        assert_eq!("2432902008176640000", FACTORIAL[20].to_string(), "20!");
        assert_eq!("51090942171709440000", FACTORIAL[21].to_string(), "21!");
        assert_eq!("1124000727777607680000", FACTORIAL[22].to_string(), "22!");
        assert_eq!("25852016738884976640000", FACTORIAL[23].to_string(), "23!");
        assert_eq!("620448401733239439360000", FACTORIAL[24].to_string(), "24!");
        assert_eq!("15511210043330985984000000", FACTORIAL[25].to_string(), "25!");
        assert_eq!("403291461126605635584000000", FACTORIAL[26].to_string(), "26!");
        assert_eq!("10888869450418352160768000000", FACTORIAL[27].to_string(), "27!");
    }
}
