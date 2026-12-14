//! `@Name` mentions: which members a text addresses, and where an
//! addressed word stands in a text. A mention stands as a word: no letter
//! or digit touches it on either side.

use std::ops::Range;

/// The members a message can address: identity and display name.
pub(crate) type People = [(String, String)];

/// Whether `range` of `text` stands as a word: the characters before and
/// after it, if any, are neither letters nor digits.
fn stands_as_word(text: &str, range: Range<usize>) -> bool {
    let bound = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    bound(text[..range.start].chars().next_back()) && bound(text[range.end..].chars().next())
}

/// Identities whose display name the text addresses as `@Name`.
pub(crate) fn mentioned(text: &str, people: &People, channel: &str) -> Vec<String> {
    let direct = airc_api::text::parse_channel(channel).is_some_and(|id| id.is_direct());
    let mut found = Vec::new();
    for (at, _) in text.match_indices('@') {
        if let Some((identity, name)) = addressed(text, at, people)
            && (!direct
                || !people
                    .iter()
                    .any(|(other, label)| label == name && other != identity))
            && !found.contains(identity)
        {
            found.push(identity.clone());
        }
    }
    found
}

/// The member whose name follows the `@` at byte `at` of `text`, when the
/// `@` starts a word and the name ends one. Of several names that fit, the
/// longest.
pub(crate) fn addressed<'a>(
    text: &str,
    at: usize,
    people: &'a People,
) -> Option<&'a (String, String)> {
    let rest = &text[at + 1..];
    people
        .iter()
        .filter(|(_, name)| {
            !name.is_empty()
                && rest.starts_with(name.as_str())
                && stands_as_word(text, at..at + 1 + name.len())
        })
        .max_by_key(|(_, name)| name.len())
}

/// The first of `words` in `text` that stands as a word, and of those that
/// start there the longest.
pub(crate) fn first(text: &str, words: &[String]) -> Option<Range<usize>> {
    words
        .iter()
        .filter(|word| !word.is_empty())
        .filter_map(|word| {
            text.match_indices(word.as_str())
                .map(|(at, _)| at..at + word.len())
                .find(|range| stands_as_word(text, range.clone()))
        })
        .min_by_key(|range| (range.start, std::cmp::Reverse(range.end)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn people() -> Vec<(String, String)> {
        [("id:a", "Ann"), ("id:b", "Ann Lee"), ("id:c", "Bo")]
            .map(|(identity, name)| (identity.to_owned(), name.to_owned()))
            .into()
    }

    #[test]
    fn a_message_addresses_the_members_named_after_an_at_sign() {
        let people = people();
        assert_eq!(
            mentioned("Hey @Bo, ask @Ann Lee. @Bo again", &people, "group"),
            ["id:c", "id:b"]
        );
        assert_eq!(mentioned("@Ann: yes", &people, "group"), ["id:a"]);
        // An address inside a word, a longer word, and an unknown name
        // address nobody.
        assert!(mentioned("mail a@Bo, @Bob, @Cy, @ Bo", &people, "group").is_empty());
    }

    #[test]
    fn the_first_word_found_is_the_earliest_and_then_the_longest() {
        let words = ["@Ann".to_owned(), "@Ann Lee".to_owned()];
        assert_eq!(first("x@Ann, @Annie, @Ann Lee", &words), Some(15..23));
        assert_eq!(first("@Ann.", &words), Some(0..4));
        assert_eq!(first("a@Ann", &words), None);
    }
}
