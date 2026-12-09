//! Moments as the agents write them (RFC 3339) read as Unix seconds. No time zone database: an offset is
//! all an RFC 3339 moment carries.

/// Days from 1970-01-01 to a civil date (proleptic Gregorian calendar).
fn days(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let month = i64::from(month);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn number(text: &str, range: std::ops::Range<usize>) -> Option<i64> {
    let part = text.get(range)?;
    part.bytes().all(|b| b.is_ascii_digit()).then(|| part.parse().ok())?
}

/// `2026-12-04T19:52:39.123Z` or `…+01:00` as Unix seconds. Anything else is `None`, never a guess.
pub fn parse(text: &str) -> Option<f64> {
    let text = text.trim();
    if text.len() < 19 || !matches!(text.as_bytes()[10], b'T' | b't' | b' ') {
        return None;
    }
    let (year, month, day) = (number(text, 0..4)?, number(text, 5..7)?, number(text, 8..10)?);
    let (hour, minute, second) = (number(text, 11..13)?, number(text, 14..16)?, number(text, 17..19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let mut rest = &text[19..];
    let mut fraction = 0.0;
    if let Some(after) = rest.strip_prefix('.') {
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        fraction = format!("0.{}", &after[..digits]).parse().unwrap_or(0.0);
        rest = &after[digits..];
    }
    let offset = match rest {
        "Z" | "z" | "" => 0,
        _ => {
            let sign = match rest.as_bytes()[0] {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let (h, m) = (number(rest, 1..3)?, number(rest, 4..6)?);
            sign * (h * 3600 + m * 60)
        }
    };
    let whole = days(year, month as u32, day as u32) * 86_400 + hour * 3600 + minute * 60 + second - offset;
    Some(whole as f64 + fraction)
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn reads_the_moments_agents_write() {
        assert_eq!(parse("1970-01-01T00:00:00Z"), Some(0.0));
        assert_eq!(parse("2024-02-29T00:00:00Z"), Some(19_782.0 * 86_400.0));
        assert_eq!(parse("2026-12-04T19:52:39.500Z"), Some(1_796_413_959.5));
        assert_eq!(parse("2026-12-04T20:52:39+01:00"), Some(1_796_413_959.0));
    }

    #[test]
    fn refuses_what_is_not_a_moment() {
        for text in ["", "yesterday", "2026-13-01T00:00:00Z", "2026-12-04 25:00:00", "2026-12-04T19:52:39#"] {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}
