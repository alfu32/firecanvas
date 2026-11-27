//! Helpers shared by the sqlx/tiberius drivers.

/// Percent-encodes a user/password for embedding in connection URLs.
///
/// Encodes everything outside the RFC 3928 unreserved set, so passwords with
/// `@ : / # ? %` etc. survive URL parsing. Only the characters that must be
/// encoded are — matching what sqlx's URL parser expects.
pub(crate) fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Hex-encodes binary values (BLOB/BYTEA columns) into the JSON result.
pub(crate) fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2 + 2);
    out.push_str("\\x");
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_encode_keeps_unreserved_and_escapes_the_rest() {
        assert_eq!(percent_encode("plainuser"), "plainuser");
        assert_eq!(percent_encode("p@ss:word/1"), "p%40ss%3Aword%2F1");
        assert_eq!(percent_encode("a b~c.1_2-3"), "a%20b~c.1_2-3");
    }

    #[test]
    fn hex_encode_uses_pg_style_prefix() {
        assert_eq!(hex_encode(&[0xde, 0xad, 0x01]), "\\xdead01");
    }
}
