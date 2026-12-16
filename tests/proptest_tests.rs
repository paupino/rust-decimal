use proptest::prelude::*;
use rust_decimal::Decimal;

proptest! {
    #[test]
    fn test_proptest_validate_arbitrary_decimals(num in any::<Decimal>()) {
        assert!(num.is_zero() || !num.is_zero());
    }
}

#[cfg(feature = "maths")]
mod maths {
    use proptest::prelude::*;
    use rust_decimal::{Decimal, MathematicalOps};

    // Values just above or just below one: `1 ± m * 10^-scale`, half of them one unit in the
    // last place away from one (`m = 1`).
    fn near_one() -> impl Strategy<Value = Decimal> {
        let m = prop_oneof![Just(1u64), 1u64..=9_999];
        (m, 1u32..=28, any::<bool>()).prop_map(|(m, scale, above)| {
            let delta = Decimal::new(m as i64, scale);
            if above {
                Decimal::ONE + delta
            } else {
                Decimal::ONE - delta
            }
        })
    }

    proptest! {
        #[test]
        fn ln_has_the_sign_of_its_distance_from_one(x in near_one()) {
            prop_assume!(x > Decimal::ZERO);
            let ln = x.ln();
            if x > Decimal::ONE {
                prop_assert!(ln >= Decimal::ZERO, "ln({}) = {}", x, ln);
            } else {
                prop_assert!(ln <= Decimal::ZERO, "ln({}) = {}", x, ln);
            }
        }
    }
}
