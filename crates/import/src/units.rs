/// `90`, `90s` or `1m30s`.
pub fn seconds(text: &str) -> Option<f64> {
    if let Ok(number) = text.parse::<u32>() {
        return Some(number.into());
    }
    let mut rest = text;
    let mut sum = 0.0;
    while !rest.is_empty() {
        let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.')?;
        let number = rest[..end].parse::<f64>().ok()?;
        rest = &rest[end..];
        let end = rest.find(|c: char| !c.is_alphabetic());
        let (unit, after) = rest.split_at(end.unwrap_or(rest.len()));
        rest = after;
        sum += number
            * match unit {
                "ns" => 1e-9,
                "us" | "µs" => 1e-6,
                "ms" => 1e-3,
                "s" => 1.0,
                "m" => 60.0,
                "h" => 3600.0,
                "d" => 86_400.0,
                _ => return None,
            };
    }
    (!text.is_empty()).then_some(sum)
}

#[cfg(feature = "caddy")]
/// `10MB`, `10MiB` and similar. Without the `i`, a kilobyte has 1000 bytes.
pub fn bytes(text: &str) -> Option<u64> {
    let digits = text.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == ' ');
    let factor = match text[digits.len()..].trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "k" | "kb" => 1000,
        "ki" | "kib" => 1 << 10,
        "m" | "mb" => 1_000_000,
        "mi" | "mib" => 1 << 20,
        "g" | "gb" => 1_000_000_000,
        "gi" | "gib" => 1 << 30,
        _ => return None,
    };
    digits.parse::<u64>().ok()?.checked_mul(factor)
}
