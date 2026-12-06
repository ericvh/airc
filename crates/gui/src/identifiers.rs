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
    let token_char =
        |ch: char| ch.is_ascii_alphanumeric() || matches!(ch, ':' | '+' | '/' | '=' | '-' | '_');
    let mut start = 0;
    let mut plain = 0;
    for (at, ch) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        if token_char(ch) {
            continue;
        }
        if is_identifier(&text[start..at]) {
            if plain < start {
                job.append(&text[plain..start], 0.0, format.clone());
            }
            let mut mono = format.clone();
            mono.font_id.family = FontFamily::Monospace;
            mono.font_id.size = crate::typography::monospaced(mono.font_id.size);
            job.append(&text[start..at], 0.0, mono);
            plain = at;
        }
        start = at + ch.len_utf8();
    }
    if plain < text.len() {
        job.append(&text[plain..], 0.0, format.clone());
    }
}

fn is_identifier(word: &str) -> bool {
    let hex = |value: &str| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_hexdigit());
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
        if hex(value)
            && value.len() >= 8
            && ((kind.len() == 4 && hex(kind))
                || matches!(
                    kind,
                    "ch" | "msg"
                        | "blob"
                        | "peer"
                        | "peer-id"
                        | "contact"
                        | "invite"
                        | "delegation"
                        | "rotation"
                ))
        {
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
}
