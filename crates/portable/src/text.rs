/// On one line, with nothing that could pass for more than one.
pub fn line(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// On one line and at most this many characters.
pub fn short(text: &str, limit: usize) -> String {
    line(text).chars().take(limit).collect()
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
