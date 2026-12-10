//! Step arguments parsed by more than one test target: participant lists,
//! quoted lists, and data tables.

use cucumber::gherkin::Step;

/// Names in a comma-separated list with an optional final "and", as in
/// `Alice, Bob and Carol`.
pub fn names(list: &str) -> Vec<&str> {
    list.split(", ")
        .flat_map(|part| part.split(" and "))
        .collect()
}

/// Texts in a list of quoted items separated by a comma and a space, as in
/// `"one", "two"`. An empty list gives no items.
///
/// # Panics
///
/// When the list is not quoted or an item holds a quote.
pub fn quoted(list: &str) -> Vec<&str> {
    if list.is_empty() {
        return Vec::new();
    }
    let inner = list
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .unwrap_or_else(|| panic!("quote each item of {list:?}"));
    inner
        .split("\", \"")
        .inspect(|text| {
            assert!(
                !text.contains('"'),
                "separate the quoted items of {list:?} with a comma and a space"
            );
        })
        .collect()
}

/// The data rows of the step's table, after checking that its header is
/// `columns` and that it has at least one row.
///
/// # Panics
///
/// When the step has no table, the header differs, the table has no data
/// row, or a row has another number of cells.
pub fn rows<'a, const N: usize>(
    step: &'a Step,
    columns: [&str; N],
) -> impl Iterator<Item = &'a [String; N]> {
    let table = step.table.as_ref().expect("include a data table");
    let (header, rows) = table.rows.split_first().expect("include a table header");
    assert_eq!(header.as_slice(), columns);
    assert!(!rows.is_empty(), "include at least one table row");
    rows.iter().map(move |row| {
        row.as_slice()
            .try_into()
            .unwrap_or_else(|_| panic!("expected columns {columns:?}, got {row:?}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_split_on_commas_and_a_final_and() {
        assert_eq!(names("Alice"), ["Alice"]);
        assert_eq!(names("Alice and Bob"), ["Alice", "Bob"]);
        assert_eq!(names("Alice, Bob and Carol"), ["Alice", "Bob", "Carol"]);
    }

    #[test]
    fn quoted_lists_give_their_items() {
        assert!(quoted("").is_empty());
        assert_eq!(quoted(r#""one""#), ["one"]);
        assert_eq!(quoted(r#""one", "two, three""#), ["one", "two, three"]);
    }

    #[test]
    #[should_panic(expected = "quote each item")]
    fn quoted_lists_need_quotes() {
        quoted("one");
    }

    #[test]
    #[should_panic(expected = "with a comma and a space")]
    fn quoted_items_need_separators() {
        quoted(r#""one","two""#);
    }
}
