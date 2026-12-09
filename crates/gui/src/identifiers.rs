//! Typography for tokens and fingerprints embedded in human-readable text.

use egui::{Color32, FontFamily, FontId, TextFormat, text::LayoutJob};

pub(crate) fn label(text: &str, size: f32, color: Color32) -> LayoutJob {
    styled(text, FontId::proportional(size), color)
}

pub(crate) fn styled(text: &str, font: FontId, color: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    append(&mut job, text, &TextFormat::simple(font, color));
    job
}

pub(crate) fn append(job: &mut LayoutJob, text: &str, format: &TextFormat) {
    if format.font_id.family == FontFamily::Monospace {
        job.append(text, 0.0, format.clone());
        return;
    }
    // Token characters are ASCII, so words are found byte by byte. A word
    // starts and ends next to an ASCII byte, on character boundaries. The
    // scan notes whether a word holds a colon or a digit and whether it is
    // all hex: without a colon or a digit, only a hex word of 16 bytes or
    // more can be an identifier, so other words skip the full test.
    let bytes = text.as_bytes();
    let mut at = 0;
    let mut plain = 0;
    while at < bytes.len() {
        while at < bytes.len() && CLASS[usize::from(bytes[at])] & TOKEN == 0 {
            at += 1;
        }
        let start = at;
        let mut any = 0;
        let mut all = HEX;
        while let Some(&byte) = bytes.get(at) {
            let class = CLASS[usize::from(byte)];
            if class & TOKEN == 0 {
                break;
            }
            any |= class;
            all &= class;
            at += 1;
        }
        let candidate = any & MARK != 0 || (at - start >= 16 && all & HEX != 0);
        if candidate && is_identifier(&text[start..at]) {
            if plain < start {
                job.append(&text[plain..start], 0.0, format.clone());
            }
            let mut mono = format.clone();
            mono.font_id.family = FontFamily::Monospace;
            mono.font_id.size = crate::typography::monospaced(mono.font_id.size);
            job.append(&text[start..at], 0.0, mono);
            plain = at;
        }
    }
    if plain < text.len() {
        job.append(&text[plain..], 0.0, format.clone());
    }
}

/// A byte that can be part of a token.
const TOKEN: u8 = 1;
/// A colon or a digit.
const MARK: u8 = 2;
/// A hex digit.
const HEX: u8 = 4;

/// The classes of each byte.
const CLASS: [u8; 256] = {
    let mut class = [0; 256];
    let mut byte = 0;
    while byte < 256 {
        let b = byte as u8;
        if b.is_ascii_alphanumeric() || matches!(b, b':' | b'+' | b'/' | b'=' | b'-' | b'_') {
            class[byte] |= TOKEN;
        }
        if b == b':' || b.is_ascii_digit() {
            class[byte] |= MARK;
        }
        if b.is_ascii_hexdigit() {
            class[byte] |= HEX;
        }
        byte += 1;
    }
    class
};

/// Whether `word` is set in monospace: a token of `airc_api::text`, whole
/// or shortened, or a digest, address, or hash of another notation.
fn is_identifier(word: &str) -> bool {
    let hex = |value: &str| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_hexdigit());
    // Most words of prose: without a colon or a digit, only a long hex
    // string qualifies.
    if !word
        .bytes()
        .any(|byte| byte == b':' || byte.is_ascii_digit())
    {
        return word.len() >= 16 && hex(word);
    }
    let word = word.trim_end_matches(':');
    if let Some(value) = word.strip_prefix("0x") {
        return value.len() >= 2 && hex(value);
    }
    if let Some((kind, value)) = word.split_once(':') {
        if kind.eq_ignore_ascii_case("sha256") || kind.eq_ignore_ascii_case("sha512") {
            return value.len() >= 16
                && value.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'=' | b'-' | b'_')
                });
        }
        if airc_api::text::is_token(word) {
            return true;
        }
        let mut parts = word.split(':');
        if parts.clone().count() >= 8 && parts.all(|part| part.len() == 2 && hex(part)) {
            return true;
        }
    }
    hex(word)
        && (word.len() >= 16
            || (word.len() >= 7
                && word.bytes().any(|byte| byte.is_ascii_digit())
                && word.bytes().any(|byte| byte.is_ascii_alphabetic())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_tokens_in_mixed_prose_receive_monospace() {
        let job = label(
            "Owner 0001:89abcdef, hash 3ab4c5d, user 1234567.",
            14.0,
            Color32::WHITE,
        );
        let mono: Vec<_> = job
            .sections
            .iter()
            .filter(|section| section.format.font_id.family == FontFamily::Monospace)
            .map(|section| &job.text[section.byte_range.start.0..section.byte_range.end.0])
            .collect();
        assert_eq!(mono, ["0001:89abcdef", "3ab4c5d"]);
    }

    #[test]
    fn tokens_next_to_characters_of_several_bytes_are_found() {
        let text = "é0001:89abcdef—ok 🙂deadbeefdeadbeef🙂 ü 1234567ab";
        let job = label(text, 14.0, Color32::WHITE);
        let sections: Vec<_> = job
            .sections
            .iter()
            .map(|section| {
                (
                    section.format.font_id.family == FontFamily::Monospace,
                    &job.text[section.byte_range.start.0..section.byte_range.end.0],
                )
            })
            .collect();
        assert_eq!(
            sections,
            [
                (false, "é"),
                (true, "0001:89abcdef"),
                (false, "—ok 🙂"),
                (true, "deadbeefdeadbeef"),
                (false, "🙂 ü "),
                (true, "1234567ab"),
            ]
        );
    }

    #[test]
    fn tokens_digests_and_hashes_are_identifiers_and_words_are_not() {
        let identity = format!("0001:{}", "ab".repeat(32));
        let channel = format!("ch:{}", "cd".repeat(34));
        for word in [
            identity.as_str(),
            airc_api::text::short(&identity),
            channel.as_str(),
            airc_api::text::short(&channel),
            "msg:0123456789abcdef",
            "blob:0123456789abcdef",
            "peer:0123456789",
            "contact:0123456789",
            "invite:0123456789",
            "delegation:0123456789",
            "rotation:0123456789",
            "owner:0123456789",
            "quorum:0123456789",
            "0001:89abcdef:",
            "sha256:47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=",
            "SHA512:0123456789abcdef",
            "0x1f",
            "00:1a:2b:3c:4d:5e:6f:70",
            "0123456789abcdef",
            "3ab4c5d",
        ] {
            assert!(is_identifier(word), "{word}");
        }
        for word in [
            "0001:89abcde",
            "ch:0123456",
            "chan:0123456789",
            "sha256:short",
            "0x1",
            "1234567",
            "abcdefa",
            "deadbeef",
            "hello",
            "re:0123456789",
        ] {
            assert!(!is_identifier(word), "{word}");
        }
    }
}
