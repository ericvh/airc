//! Validation for single-grapheme Unicode reactions.

use unicode_properties::emoji::{
    UnicodeEmoji, is_emoji_presentation_selector, is_regional_indicator, is_zwj,
};
use unicode_segmentation::UnicodeSegmentation;

/// Whether this string is one emoji grapheme suitable for a reaction.
pub fn is_reaction_emoji(value: &str) -> bool {
    if value.is_empty()
        || value.len() > crate::limits::MAX_REACTION_EMOJI_BYTES
        || value.graphemes(true).nth(1).is_some()
    {
        return false;
    }
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if first.is_ascii_digit() || matches!(first, '#' | '*') {
        return matches!(chars.as_str(), "\u{20e3}" | "\u{fe0f}\u{20e3}");
    }
    if is_regional_indicator(first) {
        return chars.next().is_some_and(is_regional_indicator) && chars.next().is_none();
    }
    first.is_emoji_char()
        && !first.is_emoji_component()
        && !value.ends_with('\u{200d}')
        && chars.all(|ch| {
            ch.is_emoji_char_or_emoji_component()
                || is_zwj(ch)
                || is_emoji_presentation_selector(ch)
        })
}

/// The form of a reaction emoji under which reactions are counted
/// together: the emoji without variation selector 16 (U+FE0F), so `❤️`
/// and `❤` are one reaction.
pub fn normalize_reaction_emoji(emoji: &str) -> String {
    emoji.replace('\u{fe0f}', "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reactions_accept_single_emoji_graphemes_only() {
        for good in ["🎉", "👍🏽", "❤️", "👩‍💻", "🏳️‍🌈", "🇵🇹", "1️⃣"]
        {
            assert!(is_reaction_emoji(good), "{good}");
        }
        for bad in ["", "hello", "7", "👍👍", "👍 text", "👍\u{200d}", "🇵", "🏽"] {
            assert!(!is_reaction_emoji(bad), "{bad}");
        }
    }

    #[test]
    fn normalization_removes_variation_selector_16() {
        assert_eq!(normalize_reaction_emoji("❤\u{fe0f}"), "❤");
        assert_eq!(normalize_reaction_emoji("1\u{fe0f}\u{20e3}"), "1\u{20e3}");
        assert_eq!(normalize_reaction_emoji("👍🏽"), "👍🏽");
    }
}
