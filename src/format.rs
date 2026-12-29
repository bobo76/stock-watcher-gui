use jiff::{Timestamp, tz::TimeZone};

/// Shown in place of a value the service does not have.
pub const MISSING: &str = "-";

pub fn number(value: Option<f64>) -> String {
    value.map_or_else(|| MISSING.to_owned(), |value| format!("{value:.2}"))
}

pub fn percent(value: Option<f64>) -> String {
    value.map_or_else(|| MISSING.to_owned(), |value| format!("{value:+.2}%"))
}

pub fn time(at: Option<Timestamp>, time_zone: &TimeZone) -> String {
    at.map_or_else(
        || MISSING.to_owned(),
        |at| {
            at.to_zoned_datetime(time_zone.clone())
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        },
    )
}
