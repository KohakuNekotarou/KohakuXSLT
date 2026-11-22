//! The Integer tests (ported from the C++ test_integer, expectations unchanged).

use super::integer::Integer;

fn p(lexical: &str) -> Integer {
    Integer::parse(lexical).unwrap_or_else(|| panic!("{lexical} does not parse"))
}

fn s(v: &Integer) -> String {
    v.to_string()
}

fn parses(lexical: &str) -> bool {
    Integer::parse(lexical).is_some()
}

fn hundred() -> String {
    "1234567890".repeat(10)
}

fn i(v: i64) -> Integer {
    Integer::from(v)
}

#[test]
fn integer_parse_and_format() {
    assert_eq!(s(&p("0")), "0");
    assert_eq!(s(&p("-0")), "0");
    assert_eq!(s(&p("+12")), "12");
    assert_eq!(s(&p("007")), "7");
    assert_eq!(s(&p("-9223372036854775808")), "-9223372036854775808");
    assert_eq!(s(&p(&hundred())), hundred());
    assert_eq!(s(&p(&format!("-{}", hundred()))), format!("-{}", hundred()));
    assert_eq!(s(&p("000000000000000000000000000000000000000042")), "42");
    assert!(!parses(""));
    assert!(!parses("+"));
    assert!(!parses("-"));
    assert!(!parses("--1"));
    assert!(!parses("1.0"));
    assert!(!parses(" 1"));
    assert!(!parses("1 "));
    assert!(!parses("1e3"));
    assert!(!parses("0x10"));
    assert!(!parses("\u{FF11}\u{FF12}\u{FF13}")); // full-width 123
    assert!(p("9223372036854775807").fits_i64());
    assert!(!p("9223372036854775808").fits_i64());
    assert_eq!(p("-9223372036854775808").as_i64(), Some(i64::MIN));
}

#[test]
fn integer_int64_boundaries() {
    let max = i(i64::MAX);
    let min = i(i64::MIN);
    assert_eq!(s(&(&max + &i(1))), "9223372036854775808");
    assert_eq!(s(&(&min - &i(1))), "-9223372036854775809");
    assert_eq!(s(&-&min), "9223372036854775808");
    assert_eq!(s(&(&min * &i(-1))), "9223372036854775808");
    assert_eq!(s(&(&max * &max)), "85070591730234615847396907784232501249");
    let (q, r) = Integer::div_mod(&min, &i(-1)).unwrap();
    assert_eq!(s(&q), "9223372036854775808");
    assert_eq!(s(&r), "0");
    assert_eq!(s(&(&i(4294967296) * &i(4294967296))), "18446744073709551616");
    // Back in range after going beyond it: the small form again.
    let back = &(&max + &i(1)) - &i(1);
    assert!(back.fits_i64());
    assert_eq!(back.as_i64(), Some(i64::MAX));
    assert!(back == max);
    let negative_back = -&(-&min);
    assert!(negative_back.fits_i64());
    assert_eq!(negative_back.as_i64(), Some(i64::MIN));
}

#[test]
fn integer_big_arithmetic() {
    let p50 = Integer::pow10(50);
    assert_eq!(s(&p50), format!("1{}", "0".repeat(50)));
    assert_eq!(s(&(&(&p50 + &i(1)) * &(&p50 - &i(1)))), "9".repeat(100));
    let p100 = Integer::pow10(100);
    let (q, r) = Integer::div_mod(&p100, &i(7)).unwrap();
    assert!(&(&q * &i(7)) + &r == p100);
    assert!(r.sign() >= 0 && r < i(7));
    let check = |a: i64, b: i64, q: i64, r: i64| {
        let (qq, rr) = Integer::div_mod(&i(a), &i(b)).unwrap();
        assert!(qq == i(q) && rr == i(r), "{a} {b}");
    };
    check(-7, 2, -3, -1);
    check(7, -2, -3, 1);
    check(-7, -2, 3, -1);
    check(7, 2, 3, 1);
    assert!(Integer::div_mod(&i(1), &i(0)).is_none());
    assert!(Integer::div_mod(&p100, &i(0)).is_none());
    let (q, r) = Integer::div_mod(&-&p100, &p50).unwrap();
    assert!(q == -&p50 && r == i(0));
    assert_eq!(s(&i(12).multiply_pow10(30)), format!("12{}", "0".repeat(30)));
    assert_eq!(s(&i(-5).multiply_pow10(0)), "-5");
    assert_eq!(s(&(&p(&hundred()) - &p(&hundred()))), "0");
    assert!(&p(&hundred()) - &p(&hundred()) == i(0));
}

/// The C++ test's xorshift generator, so the same numbers come up.
struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// A random integer of `digits` digits, of either sign.
    fn integer(&mut self, digits: u64) -> Integer {
        let mut s = String::new();
        s.push(char::from(b'1' + (self.next() % 9) as u8));
        for _ in 1..digits {
            s.push(char::from(b'0' + (self.next() % 10) as u8));
        }
        if self.next().is_multiple_of(2) {
            s.insert(0, '-');
        }
        p(&s)
    }
}

#[test]
fn integer_division_cross_check() {
    let mut g = XorShift(0x9E37_79B9_7F4A_7C15);
    for _ in 0..200 {
        let ad = 1 + g.next() % 120;
        let a = g.integer(ad);
        let bd = 1 + g.next() % 60;
        let b = g.integer(bd);
        let (q, r) = Integer::div_mod(&a, &b).unwrap();
        assert!(&(&q * &b) + &r == a);
        let abs_r = if r.sign() < 0 { -&r } else { r.clone() };
        let abs_b = if b.sign() < 0 { -&b } else { b.clone() };
        assert!(abs_r < abs_b);
        assert!(r.sign() == 0 || r.sign() == a.sign());
    }
}

#[test]
fn integer_compare_and_double() {
    assert!(p("-10") < p("9"));
    assert!(p("123456789012345678901234567890") > p("123456789012345678901234567889"));
    assert!(p("-123456789012345678901234567890") < p("-123456789012345678901234567889"));
    assert!(p(&format!("-{}", hundred())) < i(i64::MIN));
    assert!(p(&hundred()) > i(i64::MAX));
    assert!(p(&hundred()) != p(&format!("{}0", hundred())));
    assert_eq!(p("9223372036854775808").to_f64(), 9_223_372_036_854_775_808.0);
    assert_eq!(p("9007199254740993").to_f64(), 9_007_199_254_740_992.0); // a tie rounds to even
    assert!(p(&format!("1{}", "0".repeat(400))).to_f64() == f64::INFINITY);
    assert!(p(&format!("-1{}", "0".repeat(400))).to_f64() == f64::NEG_INFINITY);
    assert_eq!(s(&Integer::from_f64(-2.9)), "-2");
    assert_eq!(s(&Integer::from_f64(0.5)), "0");
    assert_eq!(s(&Integer::from_f64(9_007_199_254_740_993.0)), "9007199254740992");
    assert_eq!(s(&Integer::from_f64(-9_223_372_036_854_775_808.0)), "-9223372036854775808");
    assert_eq!(
        s(&Integer::from_f64(1e300)),
        "1000000000000000052504760255204420248704468581108159154915854115511802457988908195786371375080447\
         8640437044438328838781769425232353604305756447921847867069828483872009265758037378302337947880900\
         59368953234970799945081119038967640880074652742780142494579258788820056842838115669472196386865459\
         400540160"
    );
    assert_eq!(p("0").decimal_digits(), 1);
    assert_eq!(p("-12345").decimal_digits(), 5);
    assert_eq!(i(i64::MIN).decimal_digits(), 19);
    assert_eq!(Integer::pow10(100).decimal_digits(), 101);
}
