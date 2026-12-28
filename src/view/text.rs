//! Numbers and lists as people read them.

/// Bytes, e.g. "1.2 GiB", with a no-break space.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
    if bytes < 1024 {
        return format!("{bytes}\u{a0}B");
    }
    let power = bytes.ilog2() / 10;
    #[expect(clippy::cast_precision_loss, reason = "one decimal is shown")]
    let amount = bytes as f64 / f64::from(power * 10).exp2();
    format!("{amount:.1}\u{a0}{}", UNITS[power as usize - 1])
}

/// "1 window", "2 windows", or with another ending "2 processes".
pub fn plural(count: u64, word: &str, ending: &str) -> String {
    format!("{count} {word}{}", if count == 1 { "" } else { ending })
}

/// The first names, each one once, and how many more there are.
pub fn some_names<'a>(names: impl Iterator<Item = &'a str>) -> String {
    const SHOWN: usize = 6;
    let mut different: Vec<&str> = Vec::new();
    for name in names {
        if !different.contains(&name) {
            different.push(name);
        }
    }
    let shown = different[..different.len().min(SHOWN)].join(", ");
    match different.len().saturating_sub(SHOWN) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// Uptime as "3d 4h", "4h 12m" or "12m".
pub fn duration(seconds: f64) -> String {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "whole minutes since the start"
    )]
    let minutes = (seconds / 60.0) as u64;
    let (days, hours, minutes) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    match (days, hours) {
        (0, 0) => format!("{minutes}m"),
        (0, _) => format!("{hours}h {minutes}m"),
        _ => format!("{days}d {hours}h"),
    }
}

#[cfg(test)]
mod tests;
