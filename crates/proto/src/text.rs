//! Rules for text written by another participant.

/// Whether a display would act on the character in text written by another
/// participant instead of showing it: control characters, line and
/// paragraph separators, characters that change the direction of text, and
/// invisible characters that hide or join others (soft hyphen, zero-width
/// space, word joiner and the invisible operators, byte order mark). Every
/// client replaces these before showing peer text, and a
/// [`SignedName`](crate::SignedName) contains none.
pub fn acts(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00ad}'
                | '\u{061c}'
                | '\u{200b}'
                | '\u{200e}'
                | '\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
        )
}

/// Why [`http_address`] refuses an address.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AddressFault {
    /// The scheme is not `http://` or `https://`.
    Scheme,
    /// No host, or a byte outside printable ASCII, or a query, fragment,
    /// user information or backslash.
    Shape,
}

/// Checks a plain HTTP or HTTPS address: the scheme in lower case, a
/// host, and printable ASCII without `?`, `#`, `@` or `\`. Neither
/// resolved nor parsed further.
pub(crate) fn http_address(address: &str) -> Result<(), AddressFault> {
    let rest = address
        .strip_prefix("https://")
        .or_else(|| address.strip_prefix("http://"))
        .ok_or(AddressFault::Scheme)?;
    let host = rest.split('/').next().unwrap_or_default();
    if host.is_empty()
        || !address
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && !matches!(byte, b'?' | b'#' | b'@' | b'\\'))
    {
        return Err(AddressFault::Shape);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn invisible_and_direction_characters_act_and_letters_do_not() {
        for c in [
            '\u{0}', '\u{1b}', '\n', '\u{00ad}', '\u{061c}', '\u{200b}', '\u{200e}', '\u{2028}',
            '\u{202e}', '\u{2060}', '\u{2066}', '\u{2069}', '\u{206f}', '\u{feff}',
        ] {
            assert!(super::acts(c), "{c:?}");
        }
        for c in ['a', ' ', 'é', '\u{200d}', '\u{fe0f}', '😀'] {
            assert!(!super::acts(c), "{c:?}");
        }
    }
}
