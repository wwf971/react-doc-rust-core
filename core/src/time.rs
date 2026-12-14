//! Times as react-doc writes them (src/lib/time-text.js): `20260520_23250530+09`, the local time to
//! the hundredth of a second, then the offset of the zone in whole hours.

use chrono::{DateTime, Local, Offset, TimeZone, Timelike};

pub fn time_text_of<Tz: TimeZone>(date: &DateTime<Tz>) -> String
where
    Tz::Offset: std::fmt::Display,
{
    // as the page does: -Math.round(getTimezoneOffset() / 60), a half rounded toward +infinity
    let offset_js_minutes = -(date.offset().fix().local_minus_utc() as f64) / 60.0;
    let zone_hours = -((offset_js_minutes / 60.0 + 0.5).floor() as i64);
    let centi = date.nanosecond() / 10_000_000;
    format!(
        "{}{:02}{}{:02}",
        date.format("%Y%m%d_%H%M%S"),
        centi.min(99),
        if zone_hours < 0 { '-' } else { '+' },
        zone_hours.abs()
    )
}

/// the time of now, in the zone of the machine
pub fn time_text_get() -> String {
    time_text_of(&Local::now())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    #[test]
    fn time_text_has_its_zone() {
        let zone = FixedOffset::east_opt(9 * 3600).unwrap();
        let date = zone.with_ymd_and_hms(2026, 5, 20, 23, 25, 5).unwrap() + chrono::Duration::milliseconds(304);
        assert_eq!(time_text_of(&date), "20260520_23250530+09");
        let west = FixedOffset::west_opt(3 * 3600 + 1800).unwrap();
        let date = west.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
        assert_eq!(time_text_of(&date), "20260102_03040500-04");
        let india = FixedOffset::east_opt(5 * 3600 + 1800).unwrap();
        assert_eq!(time_text_of(&india.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap()), "20260102_03040500+05");
        assert_eq!(time_text_get().len(), "20260520_23250530+09".len());
    }
}
