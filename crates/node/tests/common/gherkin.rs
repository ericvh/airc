//! Participant lists and data tables shared by the Node feature targets.

/// Names in a comma-separated list with an optional final "and".
pub fn names(list: &str) -> Vec<&str> {
    list.split(", ")
        .flat_map(|part| part.split(" and "))
        .collect()
}

/// Validates the table columns and returns at least one row of data.
pub fn table_rows<'a, const N: usize>(
    step: &'a cucumber::gherkin::Step,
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
