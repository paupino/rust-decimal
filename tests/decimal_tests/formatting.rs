use core::str::FromStr;
use rust_decimal::Decimal;

#[test]
fn it_formats() {
    let a = Decimal::from_str("233.323223").unwrap();
    assert_eq!(format!("{a}"), "233.323223");
    assert_eq!(format!("{a:.9}"), "233.323223000");
    assert_eq!(format!("{a:.0}"), "233");
    assert_eq!(format!("{a:.2}"), "233.32");
    assert_eq!(format!("{a:010.2}"), "0000233.32");
    assert_eq!(format!("{a:0<10.2}"), "233.320000");
}

#[test]
fn it_formats_with_precision_rounds_instead_of_truncates() {
    // A precision below the scale must round like float formatting, not truncate.
    let tests = [
        ("2.999", "3.00"), // 9s carry into the integer part
        ("1.119", "1.12"),
        ("0.996", "1.00"),
        ("9.9999", "10.00"),
        ("-1.119", "-1.12"),
        ("-0.001", "0.00"), // rounding to zero drops the negative sign
        ("233.329", "233.33"),
        ("0.125", "0.12"), // exact tie rounds to even, like f64
        ("0.135", "0.14"), // exact tie rounds to even, like f64
    ];
    for (value, expected) in &tests {
        let a = Decimal::from_str(value).unwrap();
        assert_eq!(&format!("{a:.2}"), *expected, "format!(\"{{:.2}}\", {a})");
    }
    // Zero precision.
    assert_eq!(format!("{:.0}", Decimal::from_str("3.5").unwrap()), "4");
    assert_eq!(format!("{:.0}", Decimal::from_str("2.5").unwrap()), "2");
    // Precision at or above the scale still pads with zeros.
    let a = Decimal::from_str("233.32").unwrap();
    assert_eq!(format!("{a:.4}"), "233.3200");
}

#[test]
fn it_formats_neg() {
    let a = Decimal::from_str("-233.323223").unwrap();
    assert_eq!(format!("{a}"), "-233.323223");
    assert_eq!(format!("{a:.9}"), "-233.323223000");
    assert_eq!(format!("{a:.0}"), "-233");
    assert_eq!(format!("{a:.2}"), "-233.32");
    assert_eq!(format!("{a:010.2}"), "-000233.32");
    assert_eq!(format!("{a:0<10.2}"), "-233.32000");
}
#[test]
fn it_formats_small() {
    let a = Decimal::from_str("0.2223").unwrap();
    assert_eq!(format!("{a}"), "0.2223");
    assert_eq!(format!("{a:.9}"), "0.222300000");
    assert_eq!(format!("{a:.0}"), "0");
    assert_eq!(format!("{a:.2}"), "0.22");
    assert_eq!(format!("{a:010.2}"), "0000000.22");
    assert_eq!(format!("{a:0<10.2}"), "0.22000000");
}
#[test]
fn it_formats_small_leading_zeros() {
    let a = Decimal::from_str("0.0023554701772169").unwrap();
    assert_eq!(format!("{a}"), "0.0023554701772169");
    assert_eq!(format!("{a:.9}"), "0.002355470");
    assert_eq!(format!("{a:.0}"), "0");
    assert_eq!(format!("{a:.2}"), "0.00");
    assert_eq!(format!("{a:010.2}"), "0000000.00");
    assert_eq!(format!("{a:0<10.2}"), "0.00000000");
}
#[test]
fn it_formats_small_neg() {
    let a = Decimal::from_str("-0.2223").unwrap();
    assert_eq!(format!("{a}"), "-0.2223");
    assert_eq!(format!("{a:.9}"), "-0.222300000");
    assert_eq!(format!("{a:.0}"), "0"); // rounded to zero, so the sign is dropped
    assert_eq!(format!("{a:.2}"), "-0.22");
    assert_eq!(format!("{a:010.2}"), "-000000.22");
    assert_eq!(format!("{a:0<10.2}"), "-0.2200000");
}

#[test]
fn it_formats_zero() {
    let a = Decimal::from_str("0").unwrap();
    assert_eq!(format!("{a}"), "0");
    assert_eq!(format!("{a:.9}"), "0.000000000");
    assert_eq!(format!("{a:.0}"), "0");
    assert_eq!(format!("{a:.2}"), "0.00");
    assert_eq!(format!("{a:010.2}"), "0000000.00");
    assert_eq!(format!("{a:0<10.2}"), "0.00000000");
}

#[test]
fn it_formats_int() {
    let a = Decimal::from_str("5").unwrap();
    assert_eq!(format!("{a}"), "5");
    assert_eq!(format!("{a:.9}"), "5.000000000");
    assert_eq!(format!("{a:.0}"), "5");
    assert_eq!(format!("{a:.2}"), "5.00");
    assert_eq!(format!("{a:010.2}"), "0000005.00");
    assert_eq!(format!("{a:0<10.2}"), "5.00000000");
}

#[test]
fn it_formats_mantissas_around_64_bits() {
    for (mantissa, scale, expected) in [
        (u128::from(u64::MAX), 0, "18446744073709551615"),
        (1u128 << 64, 0, "18446744073709551616"),
        (1u128 << 64, 10, "1844674407.3709551616"),
        // nine digits from the 96 bit part which are all zeros, or start with zeros
        ((1u128 << 64) * 1_000_000_000, 0, "18446744073709551616000000000"),
        ((1u128 << 64) * 1_000_000_000 + 5, 0, "18446744073709551616000000005"),
        ((1u128 << 64) * 1_000_000_000 + 5, 28, "1.8446744073709551616000000005"),
        (1, 28, "0.0000000000000000000000000001"),
    ] {
        let (lo, mid, hi) = (mantissa as u32, (mantissa >> 32) as u32, (mantissa >> 64) as u32);
        let positive = Decimal::from_parts(lo, mid, hi, false, scale);
        let negative = Decimal::from_parts(lo, mid, hi, true, scale);
        assert_eq!(positive.to_string(), expected);
        assert_eq!(negative.to_string(), format!("-{expected}"));
    }
}

#[test]
fn it_formats_max_and_min() {
    assert_eq!(Decimal::MAX.to_string(), "79228162514264337593543950335");
    assert_eq!(Decimal::MIN.to_string(), "-79228162514264337593543950335");
    let max_scaled = Decimal::from_parts(u32::MAX, u32::MAX, u32::MAX, false, 28);
    assert_eq!(max_scaled.to_string(), "7.9228162514264337593543950335");
}

#[test]
fn it_formats_96_bit_mantissas_with_precision() {
    // 1844674407.3709551616
    let a = Decimal::from_parts(0, 0, 1, false, 10);
    assert_eq!(format!("{a:.0}"), "1844674407");
    assert_eq!(format!("{a:.3}"), "1844674407.371");
    assert_eq!(format!("{a:.12}"), "1844674407.370955161600");
    assert_eq!(format!("{a:>25.3}"), "           1844674407.371");
}

#[test]
fn it_formats_large_values_with_precision() {
    assert_eq!(
        format!("{:.28}", Decimal::from(1000)),
        "1000.0000000000000000000000000000"
    );
    assert_eq!(format!("{:.3}", Decimal::MAX), "79228162514264337593543950335.000");
    assert_eq!(
        format!("{:.28}", Decimal::MIN),
        "-79228162514264337593543950335.0000000000000000000000000000"
    );
    assert_eq!(
        format!("{:061.28?}", Decimal::MIN),
        "-0079228162514264337593543950335.0000000000000000000000000000"
    );
}

#[test]
fn it_formats_precision_above_max_scale() {
    assert_eq!(format!("{:.70}", Decimal::ONE), format!("1.{}", "0".repeat(70)));
    assert_eq!(
        format!("{:.40}", Decimal::MAX),
        format!("79228162514264337593543950335.{}", "0".repeat(40))
    );
    assert_eq!(format!("{:.1000}", Decimal::NEGATIVE_ONE).len(), 1003);
}

#[test]
fn it_formats_with_precision_and_padding_like_f64() {
    // f64 holds these values exactly. It rounds where Decimal truncates, so every precision here is at
    // least the value's scale, and both types give the same output. That includes precisions above 28,
    // where the extra zeros are written separately.
    macro_rules! assert_formats_like_f64 {
        ($d:expr, $x:expr, $($fmt:literal),*) => {
            $(assert_eq!(format!($fmt, $d), format!($fmt, $x), "{} formatted with {}", $d, $fmt);)*
        };
    }
    let values = [
        ("0", 0.0),
        ("1", 1.0),
        ("-1", -1.0),
        ("1.5", 1.5),
        ("-2.25", -2.25),
        ("0.0625", 0.0625),
        ("-0.000000007450580596923828125", -0.000000007450580596923828125),
        ("12345", 12345.0),
        ("-18446744073709551616", -18446744073709551616.0),
        ("39614081257132168796771975168", 39614081257132168796771975168.0),
    ];
    for (s, x) in values {
        let d = Decimal::from_str(s).unwrap();
        assert_formats_like_f64!(
            d,
            x,
            "{:.28}",
            "{:.29}",
            "{:.70}",
            "{:+.40}",
            "{:#.40}",
            "{:5.40}",
            "{:100.40}",
            "{:<100.40}",
            "{:^101.40}",
            "{:>100.40}",
            "{:*^101.40}",
            "{:é<100.40}",
            "{:0<100.40}",
            "{:0100.40}",
            "{:+0100.40}",
            "{:<0100.40}",
            "{:+^100.40}"
        );
    }
    let mut negative_zero = Decimal::ZERO;
    negative_zero.set_sign_negative(true);
    assert_formats_like_f64!(negative_zero, -0.0, "{:.40}", "{:^101.40}", "{:+0100.40}");
}

#[cfg(any(feature = "alloc", feature = "std"))]
#[test]
fn it_formats_lower_exp() {
    let tests = [
        ("0.00001", "1e-5"),
        ("-0.00001", "-1e-5"),
        ("42.123", "4.2123e1"),
        ("-42.123", "-4.2123e1"),
        ("100", "1e2"),
        ("1.000", "1e0"),
        ("1.200", "1.2e0"),
        ("0.00100", "1e-3"),
        ("0.00120", "1.2e-3"),
        ("1200", "1.2e3"),
    ];
    for (value, expected) in &tests {
        let a = Decimal::from_str(value).unwrap();
        assert_eq!(&format!("{a:e}"), *expected, "format!(\"{{:e}}\", {a})");
    }
}

#[cfg(any(feature = "alloc", feature = "std"))]
#[test]
fn it_formats_lower_exp_padding() {
    let tests = [
        ("0.00001", "01e-5"),
        ("-0.00001", "-1e-5"),
        ("42.123", "4.2123e1"),
        ("-42.123", "-4.2123e1"),
        ("100", "001e2"),
    ];
    for (value, expected) in &tests {
        let a = Decimal::from_str(value).unwrap();
        assert_eq!(&format!("{a:05e}"), *expected, "format!(\"{{:05e}}\", {a})");
    }
}

#[cfg(any(feature = "alloc", feature = "std"))]
#[test]
fn it_formats_zero_scientific_flags() {
    for scale in [0, 3, 28] {
        let zero = Decimal::new(0, scale);
        assert_eq!(format!("{zero:e}"), "0e0");
        assert_eq!(format!("{zero:E}"), "0E0");
        assert_eq!(format!("{zero:.0e}"), "0e0");
        assert_eq!(format!("{zero:.3e}"), "0.000e0");
        assert_eq!(format!("{zero:+08.2E}"), "+00.00E0");
        assert_eq!(format!("{zero:*>8e}"), "*****0e0");
        let negative_zero = -zero;
        assert_eq!(format!("{negative_zero:.2E}"), "-0.00E0");
    }
}

#[cfg(any(feature = "alloc", feature = "std"))]
#[test]
fn it_formats_scientific_precision() {
    for (num, scale, expected_no_precision, expected_precision) in [
        (
            123456,
            10,
            "1.23456e-5",
            [
                "1e-5",
                "1.2e-5",
                "1.23e-5",
                "1.235e-5",
                "1.2346e-5",
                "1.23456e-5",
                "1.234560e-5",
                "1.2345600e-5",
            ],
        ),
        (
            123456,
            0,
            "1.23456e5",
            [
                "1e5",
                "1.2e5",
                "1.23e5",
                "1.235e5",
                "1.2346e5",
                "1.23456e5",
                "1.234560e5",
                "1.2345600e5",
            ],
        ),
        (
            1,
            0,
            "1e0",
            [
                "1e0",
                "1.0e0",
                "1.00e0",
                "1.000e0",
                "1.0000e0",
                "1.00000e0",
                "1.000000e0",
                "1.0000000e0",
            ],
        ),
        (
            -123456,
            10,
            "-1.23456e-5",
            [
                "-1e-5",
                "-1.2e-5",
                "-1.23e-5",
                "-1.235e-5",
                "-1.2346e-5",
                "-1.23456e-5",
                "-1.234560e-5",
                "-1.2345600e-5",
            ],
        ),
        (
            -100000,
            10,
            "-1e-5",
            [
                "-1e-5",
                "-1.0e-5",
                "-1.00e-5",
                "-1.000e-5",
                "-1.0000e-5",
                "-1.00000e-5",
                "-1.000000e-5",
                "-1.0000000e-5",
            ],
        ),
    ] {
        assert_eq!(format!("{:e}", Decimal::new(num, scale)), expected_no_precision);
        for (i, precision) in expected_precision.iter().enumerate() {
            assert_eq!(&format!("{:.prec$e}", Decimal::new(num, scale), prec = i), precision);
        }
    }
}

#[cfg(any(feature = "alloc", feature = "std"))]
#[test]
fn it_rounds_scientific_precision() {
    let tests = [
        ("1.999", "{:.2e}", "2.00e0"),
        ("9.999", "{:.2e}", "1.00e1"),
        ("-9.999", "{:.1e}", "-1.0e1"),
        ("0.0009999", "{:.2e}", "1.00e-3"),
        ("99999", "{:.0e}", "1e5"),
        ("1.235", "{:.2e}", "1.24e0"),
        ("1.225", "{:.2e}", "1.22e0"),
        ("1.5", "{:.0e}", "2e0"),
        ("2.5", "{:.0e}", "2e0"),
        ("79228162514264337593543950335", "{:.2e}", "7.92e28"),
        ("79228162514264337593543950335", "{:.0E}", "8E28"),
        ("1.999", "{:+09.1e}", "+0002.0e0"),
    ];
    for &(value, fmt, expected) in &tests {
        let d = Decimal::from_str(value).unwrap();
        let actual = match fmt {
            "{:.0e}" => format!("{d:.0e}"),
            "{:.1e}" => format!("{d:.1e}"),
            "{:.2e}" => format!("{d:.2e}"),
            "{:.0E}" => format!("{d:.0E}"),
            "{:+09.1e}" => format!("{d:+09.1e}"),
            _ => unreachable!(),
        };
        assert_eq!(actual, expected, "format!(\"{fmt}\", {value})");
    }
}
