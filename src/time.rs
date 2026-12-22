//! ISO 8601 times, the only format Discord uses.

/// Seconds since 1970, from text such as 2026-01-31T18:30:00Z or ...+01:00.
pub fn parse(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    if !text.is_ascii()
        || b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || !matches!(b[10], b'T' | b' ')
    {
        return None;
    }
    let n = |a: usize, z: usize| {
        let part = &text[a..z];
        part.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| part.parse::<i64>().ok())?
    };
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let (h, min, s) = (n(11, 13)?, n(14, 16)?, n(17, 19)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || min > 59 || s > 60 {
        return None;
    }
    let zone = text[19..].trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let offset = match zone.as_bytes() {
        [b'Z'] => 0,
        [sign @ (b'+' | b'-'), ..] if zone.len() == 6 => {
            let at = text.len() - 5;
            let value = n(at, at + 2)? * 3600 + n(at + 3, at + 5)? * 60;
            if *sign == b'+' { value } else { -value }
        }
        _ => return None,
    };
    Some(days(y, m, d) * 86400 + h * 3600 + min * 60 + s - offset)
}

/// Days since 1970 (Howard Hinnant's algorithm).
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let year = y.rem_euclid(400);
    let day = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + year * 365 + year / 4 - year / 100 + day - 719_468
}

pub fn format(seconds: i64) -> String {
    let (day, rest) = (seconds.div_euclid(86400), seconds.rem_euclid(86400));
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_times() {
        assert_eq!(parse("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse("2000-02-29T12:30:15.123456+00:00"), Some(951_827_415));
        assert_eq!(
            parse("2026-12-22T14:00:00+01:00"),
            parse("2026-12-22T13:00:00Z")
        );
        for bad in [
            "",
            "2026-12-22",
            "2026-13-01T00:00:00Z",
            "2026-12-22T14:00:00",
            "yesterday, around noon",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        for t in [0, 951_827_415, 1_798_000_000, 4_102_444_799] {
            assert_eq!(parse(&format(t)), Some(t));
        }
    }
}
