/// Percent-encode like Python's `urllib.parse.quote` (with `/` kept as safe).
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"_.-~/".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Decode `%XX` escapes. `None` for a malformed escape or invalid UTF-8.
pub fn unquote(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_spaces_and_brackets() {
        assert_eq!(
            quote("Game (USA) [v1.2].cia"),
            "Game%20%28USA%29%20%5Bv1.2%5D.cia"
        );
    }

    #[test]
    fn quotes_unicode() {
        assert_eq!(quote("Ґра.cia"), "%D2%90%D1%80%D0%B0.cia");
    }

    #[test]
    fn keeps_safe_chars() {
        assert_eq!(quote("a-b_c.d~e/f"), "a-b_c.d~e/f");
    }

    #[test]
    fn roundtrip() {
        for s in ["Game (USA) [v1.2].cia", "Ґра.cia", "100% & co#1?.cia"] {
            assert_eq!(unquote(&quote(s)).as_deref(), Some(s));
        }
    }

    #[test]
    fn bad_escape_is_none() {
        assert_eq!(unquote("%zz"), None);
        assert_eq!(unquote("abc%2"), None);
        assert_eq!(unquote("%FF"), None);
    }
}
