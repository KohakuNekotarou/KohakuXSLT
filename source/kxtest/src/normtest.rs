//! "kxtest normtest <TestNorm.pl>": Unicode's normalization conformance test (NormalizationTest.txt) as Perl's
//! TestNorm.pl carries it - one Test_N(source, NFC, NFD, NFKC, NFKD) a line, each string written q<d>...<d> with a
//! delimiter character d (Perl's q: a backslash before a backslash or d stands for that character) - checked against kx::unicode::normalize with the twenty equalities TestNorm.pl checks
//! (UAX #15 section 9's invariants: c2 == NFC(c1) == NFC(c2) == NFC(c3), c4 == NFC(c4) == NFC(c5), ...).

use kx::unicode::{Form, normalize};

/// The five strings of one Test_N(...) line; None when the line is not one.
fn parse_line(line: &str) -> Option<[String; 5]> {
    let mut rest = line.strip_prefix("Test_N(")?;
    let mut fields: Vec<String> = Vec::with_capacity(5);
    for i in 0..5 {
        rest = rest.strip_prefix('q')?;
        let mut chars = rest.chars();
        let delimiter = chars.next()?;
        let mut field = String::new();
        loop {
            match chars.next()? {
                c if c == delimiter => break,
                '\\' => match chars.clone().next() {
                    Some(next) if next == '\\' || next == delimiter => field.push(chars.next()?),
                    _ => field.push('\\'),
                },
                c => field.push(c),
            }
        }
        fields.push(field);
        rest = chars.as_str();
        rest = if i < 4 { rest.strip_prefix(", ")? } else { rest.strip_prefix(");")? };
    }
    fields.try_into().ok()
}

fn show(s: &str) -> String {
    s.chars().map(|c| format!("{:04X}", u32::from(c))).collect::<Vec<_>>().join(" ")
}

/// Exit code 0 when every case holds, 1 when one does not (the first 20 written out), 2 when the file cannot be
/// read or holds no case.
pub fn run_normtest(path: &str) -> u8 {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("normtest: cannot read {path}: {e}");
            return 2;
        }
    };
    let (mut cases, mut failed) = (0usize, 0usize);
    for (number, line) in text.lines().enumerate() {
        if !line.starts_with("Test_N(") {
            continue;
        }
        let Some([c1, c2, c3, c4, c5]) = parse_line(line) else {
            eprintln!("normtest: line {} is not Test_N(q..., q..., q..., q..., q...);", number + 1);
            return 2;
        };
        cases += 1;
        let checks: [(Form, &str, &str); 20] = [
            (Form::Nfc, &c1, &c2), (Form::Nfc, &c2, &c2), (Form::Nfc, &c3, &c2), (Form::Nfc, &c4, &c4), (Form::Nfc, &c5, &c4),
            (Form::Nfd, &c1, &c3), (Form::Nfd, &c2, &c3), (Form::Nfd, &c3, &c3), (Form::Nfd, &c4, &c5), (Form::Nfd, &c5, &c5),
            (Form::Nfkc, &c1, &c4), (Form::Nfkc, &c2, &c4), (Form::Nfkc, &c3, &c4), (Form::Nfkc, &c4, &c4), (Form::Nfkc, &c5, &c4),
            (Form::Nfkd, &c1, &c5), (Form::Nfkd, &c2, &c5), (Form::Nfkd, &c3, &c5), (Form::Nfkd, &c4, &c5), (Form::Nfkd, &c5, &c5),
        ];
        let wrong = checks.iter().find(|(form, input, expected)| normalize(input, *form) != *expected);
        if let Some((form, input, expected)) = wrong {
            failed += 1;
            if failed <= 20 {
                println!("line {}: {form:?}({}) = {}, expected {}", number + 1, show(input), show(&normalize(input, *form)), show(expected));
            }
        }
    }
    println!("normtest: {cases} cases, {failed} failed (Unicode {})", kx::unicode::UNICODE_VERSION);
    if cases == 0 {
        return 2;
    }
    u8::from(failed > 0)
}
