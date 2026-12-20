use crate::Decimal;
use num_traits::FromPrimitive;
use num_traits::float::FloatCore;

impl num_traits::NumCast for Decimal {
    fn from<T: num_traits::ToPrimitive>(n: T) -> Option<Self> {
        let f = n.to_f64()?;
        if !f.is_finite() {
            return None;
        }

        // Preserve full 96-bit precision for integral values (which f64 loses above 2^53),
        // while keeping -0.0 and fractional floats on the f64 path.
        if FloatCore::fract(f) == 0.0 && (f != 0.0 || f.is_sign_positive()) {
            if let Some(i) = n.to_i128() {
                return Decimal::from_i128(i);
            }

            if let Some(u) = n.to_u128() {
                return Decimal::from_u128(u);
            }
        }

        Decimal::from_f64(f)
    }
}

#[cfg(all(feature = "maths", feature = "std"))]
mod real {
    use crate::maths::MathematicalOps;
    use crate::{Decimal, RoundingStrategy};
    use num_traits::{FromPrimitive, Signed};

    const fn dec_u128(mantissa: u128, scale: u32) -> Decimal {
        Decimal::from_parts(
            mantissa as u32,
            (mantissa >> 32) as u32,
            (mantissa >> 64) as u32,
            false,
            scale,
        )
    }

    const THREE: Decimal = Decimal::from_parts(3, 0, 0, false, 0);
    const HALF: Decimal = Decimal::from_parts(5, 0, 0, false, 1);
    const QUARTER: Decimal = Decimal::from_parts(25, 0, 0, false, 2);
    const EIGHTH: Decimal = Decimal::from_parts(125, 0, 0, false, 3);
    const ONE_EIGHTY: Decimal = Decimal::from_parts(180, 0, 0, false, 0);
    const TANH_SATURATION: Decimal = Decimal::from_parts(33, 0, 0, false, 0);
    const LARGE_HYPERBOLIC: Decimal = dec_u128(100_000_000_000_000, 0);
    /// ln(2) = 0.6931471805599453094172321215
    const LN_2: Decimal = dec_u128(6_931_471_805_599_453_094_172_321_215, 28);
    /// 180 / pi = 57.295779513082320876798154814
    const RAD_TO_DEG: Decimal = dec_u128(57_295_779_513_082_320_876_798_154_814, 27);
    /// pi / 180 = 0.0174532925199432957692369077
    const DEG_TO_RAD: Decimal = dec_u128(174_532_925_199_432_957_692_369_077, 28);

    impl num_traits::real::Real for Decimal {
        fn min_value() -> Self {
            Decimal::MIN
        }

        fn min_positive_value() -> Self {
            Decimal::from_parts(1, 0, 0, false, Decimal::MAX_SCALE)
        }

        fn epsilon() -> Self {
            Self::min_positive_value()
        }

        fn max_value() -> Self {
            Decimal::MAX
        }

        fn floor(self) -> Self {
            Decimal::floor(&self)
        }

        fn ceil(self) -> Self {
            Decimal::ceil(&self)
        }

        fn round(self) -> Self {
            self.round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero)
        }

        fn trunc(self) -> Self {
            Decimal::trunc(&self)
        }

        fn fract(self) -> Self {
            Decimal::fract(&self)
        }

        fn abs(self) -> Self {
            Decimal::abs(&self)
        }

        fn signum(self) -> Self {
            if self.is_sign_negative() {
                Decimal::NEGATIVE_ONE
            } else {
                Decimal::ONE
            }
        }

        fn is_sign_positive(self) -> bool {
            Decimal::is_sign_positive(&self)
        }

        fn is_sign_negative(self) -> bool {
            Decimal::is_sign_negative(&self)
        }

        fn mul_add(self, a: Self, b: Self) -> Self {
            (self * a) + b
        }

        fn recip(self) -> Self {
            Decimal::ONE / self
        }

        fn powi(self, n: i32) -> Self {
            MathematicalOps::powi(&self, i64::from(n))
        }

        fn powf(self, n: Self) -> Self {
            MathematicalOps::powd(&self, n)
        }

        fn sqrt(self) -> Self {
            let Some(result) = MathematicalOps::sqrt(&self) else {
                panic!("Unable to calculate sqrt for negative numbers");
            };

            result
        }

        fn exp(self) -> Self {
            MathematicalOps::exp(&self)
        }

        fn exp2(self) -> Self {
            Decimal::TWO.powd(self)
        }

        fn ln(self) -> Self {
            let Some(result) = MathematicalOps::checked_ln(&self) else {
                panic!("Unable to calculate ln for non-positive numbers");
            };

            result
        }

        fn log(self, base: Self) -> Self {
            if base <= Decimal::ZERO || base == Decimal::ONE {
                panic!("Logarithm base must be positive and not equal to 1");
            }

            if self <= Decimal::ZERO {
                panic!("Unable to calculate log for non-positive numbers");
            }

            if self == Decimal::ONE {
                return Decimal::ZERO;
            }

            if self == base {
                return Decimal::ONE;
            }

            self.ln() / base.ln()
        }

        fn log2(self) -> Self {
            if self <= Decimal::ZERO {
                panic!("Unable to calculate log2 for non-positive numbers");
            }

            if self == Decimal::ONE {
                return Decimal::ZERO;
            }

            if self == Decimal::TWO {
                return Decimal::ONE;
            }

            self.ln() / LN_2
        }

        fn log10(self) -> Self {
            let Some(result) = MathematicalOps::checked_log10(&self) else {
                panic!("Unable to calculate log10 for non-positive numbers");
            };

            result
        }

        fn to_degrees(self) -> Self {
            self.checked_mul(ONE_EIGHTY)
                .map(|x| x / Decimal::PI)
                .unwrap_or_else(|| self * RAD_TO_DEG)
        }

        fn to_radians(self) -> Self {
            self.checked_mul(Decimal::PI)
                .map(|x| x / ONE_EIGHTY)
                .unwrap_or_else(|| self * DEG_TO_RAD)
        }

        fn max(self, other: Self) -> Self {
            Decimal::max(self, other)
        }

        fn min(self, other: Self) -> Self {
            Decimal::min(self, other)
        }

        fn abs_sub(self, other: Self) -> Self {
            Signed::abs_sub(&self, &other)
        }

        fn cbrt(self) -> Self {
            if self.is_zero() {
                return self;
            }

            let a = self.abs();
            let mut y = Decimal::from_f64(a.as_f64().cbrt())
                .filter(|v| !v.is_zero())
                .unwrap_or(Decimal::ONE);
            let mut prev = Decimal::ZERO;

            // Newton-Raphson: y_{k+1} = (2*y_k + a / y_k^2) / 3
            for _ in 0..32 {
                let next = (Decimal::TWO * y + (a / y) / y) / THREE;
                if next == y || next == prev {
                    y = next;
                    break;
                }

                prev = y;
                y = next;
            }

            if self.is_sign_negative() { -y } else { y }
        }

        fn hypot(self, other: Self) -> Self {
            let a = self.abs();
            let b = other.abs();
            let (hi, lo) = if a >= b { (a, b) } else { (b, a) };

            if hi.is_zero() {
                return Decimal::ZERO;
            }

            let r = lo / hi;

            hi * (Decimal::ONE + r * r).sqrt()
        }

        fn sin(self) -> Self {
            MathematicalOps::sin(&self)
        }

        fn cos(self) -> Self {
            MathematicalOps::cos(&self)
        }

        fn tan(self) -> Self {
            MathematicalOps::tan(&self)
        }

        fn asin(self) -> Self {
            if self < Decimal::NEGATIVE_ONE || self > Decimal::ONE {
                panic!("Unable to calculate asin outside [-1, 1]");
            }

            if self.is_zero() {
                return Decimal::ZERO;
            }

            if self == Decimal::ONE {
                return Decimal::HALF_PI;
            }

            if self == Decimal::NEGATIVE_ONE {
                return -Decimal::HALF_PI;
            }

            let a = self.abs();
            let denom = ((Decimal::ONE - a) * (Decimal::ONE + a)).sqrt();

            match self.checked_div(denom) {
                Some(ratio) => ratio.atan(),
                None if self.is_sign_negative() => -Decimal::HALF_PI,
                None => Decimal::HALF_PI,
            }
        }

        fn acos(self) -> Self {
            if self < Decimal::NEGATIVE_ONE || self > Decimal::ONE {
                panic!("Unable to calculate acos outside [-1, 1]");
            }

            if self == Decimal::ONE {
                return Decimal::ZERO;
            }

            if self == Decimal::NEGATIVE_ONE {
                return Decimal::PI;
            }

            if self.is_zero() {
                return Decimal::HALF_PI;
            }

            // arccos(x) = 2 * arctan(sqrt((1 - x) / (1 + x))), accurate near x = 1.
            let ratio = ((Decimal::ONE - self) / (Decimal::ONE + self)).sqrt();

            Decimal::TWO * ratio.atan()
        }

        fn atan(self) -> Self {
            if self.is_zero() {
                return Decimal::ZERO;
            }

            if self.is_sign_negative() {
                return -(-self).atan();
            }

            if self > Decimal::ONE {
                let inv = Decimal::ONE / self;
                if inv.is_zero() {
                    return Decimal::HALF_PI;
                }

                return Decimal::HALF_PI - inv.atan();
            }

            // Half-angle reduction: atan(x) = 2 * atan(x / (1 + sqrt(1 + x^2)))
            let mut t = self;
            let mut scale_factor = Decimal::ONE;

            while t > EIGHTH {
                t = t / (Decimal::ONE + (Decimal::ONE + t * t).sqrt());
                scale_factor *= Decimal::TWO;
            }

            // Alternating Maclaurin series: sum_{k=0} (-1)^k * t^(2k+1) / (2k+1)
            let t2 = t * t;
            let mut sum = t;
            let mut power = t;

            for k in 1u32..64 {
                power *= t2;
                let denom = Decimal::from_parts(2 * k + 1, 0, 0, false, 0);
                let term = power / denom;
                if term.is_zero() {
                    break;
                }

                if k % 2 == 1 {
                    sum -= term;
                } else {
                    sum += term;
                }
            }

            scale_factor * sum
        }

        fn atan2(self, other: Self) -> Self {
            if other.is_zero() {
                if self > Decimal::ZERO {
                    return Decimal::HALF_PI;
                }

                if self < Decimal::ZERO {
                    return -Decimal::HALF_PI;
                }

                return Decimal::ZERO;
            }

            let Some(ratio) = self.checked_div(other) else {
                return if self.is_sign_negative() {
                    -Decimal::HALF_PI
                } else {
                    Decimal::HALF_PI
                };
            };

            if other > Decimal::ZERO {
                return ratio.atan();
            }

            if self >= Decimal::ZERO {
                ratio.atan() + Decimal::PI
            } else {
                ratio.atan() - Decimal::PI
            }
        }

        fn sin_cos(self) -> (Self, Self) {
            (self.sin(), self.cos())
        }

        fn exp_m1(self) -> Self {
            if self.is_zero() {
                return Decimal::ZERO;
            }

            if self.abs() <= HALF {
                let mut sum = self;
                let mut term = self;

                for k in 2u32..64 {
                    term = (term * self) / Decimal::from_parts(k, 0, 0, false, 0);
                    if term.is_zero() {
                        break;
                    }

                    sum += term;
                }

                return sum;
            }

            match MathematicalOps::checked_exp(&self) {
                Some(e) => e - Decimal::ONE,
                None if self.is_sign_negative() => Decimal::NEGATIVE_ONE,
                None => panic!("Exp overflowed"),
            }
        }

        fn ln_1p(self) -> Self {
            if self <= Decimal::NEGATIVE_ONE {
                panic!("Unable to calculate ln_1p for x <= -1");
            }

            if self.is_zero() {
                return Decimal::ZERO;
            }

            // ln(1 + x) = 2 * sum_{k=0} u^(2k+1) / (2k+1), where u = x / (2 + x).
            if self.abs() <= QUARTER {
                let u = self / (Decimal::TWO + self);
                let u2 = u * u;
                let mut sum = u;
                let mut power = u;

                for k in 1u32..64 {
                    power *= u2;
                    let term = power / Decimal::from_parts(2 * k + 1, 0, 0, false, 0);
                    if term.is_zero() {
                        break;
                    }

                    sum += term;
                }

                return Decimal::TWO * sum;
            }

            self.checked_add(Decimal::ONE).unwrap_or(self).ln()
        }

        fn sinh(self) -> Self {
            if self.is_zero() {
                return Decimal::ZERO;
            }

            let a = self.abs();
            let magnitude = if a <= HALF {
                let t = a.exp_m1();
                (t * (t + Decimal::TWO)) / (Decimal::TWO * (t + Decimal::ONE))
            } else if let Some(e) = MathematicalOps::checked_exp(&a) {
                (e - Decimal::ONE / e) / Decimal::TWO
            } else {
                MathematicalOps::exp(&(a - LN_2))
            };

            if self.is_sign_negative() { -magnitude } else { magnitude }
        }

        fn cosh(self) -> Self {
            if self.is_zero() {
                return Decimal::ONE;
            }

            let a = self.abs();
            if let Some(e) = MathematicalOps::checked_exp(&a) {
                (e + Decimal::ONE / e) / Decimal::TWO
            } else {
                MathematicalOps::exp(&(a - LN_2))
            }
        }

        fn tanh(self) -> Self {
            if self.is_zero() {
                return Decimal::ZERO;
            }

            let a = self.abs();
            let magnitude = if a >= TANH_SATURATION {
                Decimal::ONE
            } else {
                let t = (Decimal::TWO * a).exp_m1();
                t / (t + Decimal::TWO)
            };

            if self.is_sign_negative() { -magnitude } else { magnitude }
        }

        fn asinh(self) -> Self {
            if self.is_zero() {
                return Decimal::ZERO;
            }

            let a = self.abs();
            let magnitude = if a <= Decimal::ONE {
                let sq = (Decimal::ONE + a * a).sqrt();
                (a + (a * a) / (Decimal::ONE + sq)).ln_1p()
            } else if a >= LARGE_HYPERBOLIC {
                a.ln() + LN_2
            } else {
                (a + (a * a + Decimal::ONE).sqrt()).ln()
            };

            if self.is_sign_negative() { -magnitude } else { magnitude }
        }

        fn acosh(self) -> Self {
            if self < Decimal::ONE {
                panic!("Unable to calculate acosh for x < 1");
            }

            if self == Decimal::ONE {
                return Decimal::ZERO;
            }

            if self <= Decimal::TWO {
                let t = self - Decimal::ONE;
                return (t + (t * (t + Decimal::TWO)).sqrt()).ln_1p();
            }

            if self >= LARGE_HYPERBOLIC {
                return self.ln() + LN_2;
            }

            (self + (self * self - Decimal::ONE).sqrt()).ln()
        }

        fn atanh(self) -> Self {
            if self <= Decimal::NEGATIVE_ONE || self >= Decimal::ONE {
                panic!("Unable to calculate atanh outside (-1, 1)");
            }

            if self.is_zero() {
                return Decimal::ZERO;
            }

            let a = self.abs();
            let magnitude = ((Decimal::TWO * a) / (Decimal::ONE - a)).ln_1p() / Decimal::TWO;

            if self.is_sign_negative() { -magnitude } else { magnitude }
        }
    }
}
