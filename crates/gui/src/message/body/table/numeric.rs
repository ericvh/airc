//! Finds the columns of a table that hold numbers (ADR 0060).

/// Letters in the longest unit.
const MAX_UNIT: usize = 5;

/// Whether the body cells of a column, without its header, are all numbers
/// or blanks, at least one of them a number. One body cell is too few to
/// tell.
pub(super) fn is_numeric<'a>(cells: impl IntoIterator<Item = &'a str>) -> bool {
    let (mut count, mut numbers) = (0, 0);
    cells.into_iter().all(|cell| {
        count += 1;
        let cell = cell.trim();
        if is_number(cell) {
            numbers += 1;
            true
        } else {
            is_blank(cell)
        }
    }) && count >= 2
        && numbers > 0
}

fn is_blank(cell: &str) -> bool {
    matches!(cell, "" | "-" | "—" | "n/a")
}

/// An optional sign, digits with `,` or `_` between them, an optional
/// decimal part and exponent, and an optional unit after an optional space.
fn is_number(cell: &str) -> bool {
    let unsigned = cell.strip_prefix(['+', '-', '−']).unwrap_or(cell);
    let Some(mut rest) = digits(unsigned) else {
        return false;
    };
    while let Some(after) = rest.strip_prefix([',', '_']).and_then(digits) {
        rest = after;
    }
    if let Some(after) = rest.strip_prefix('.').and_then(digits) {
        rest = after;
    }
    if let Some(after) = rest
        .strip_prefix(['e', 'E'])
        .and_then(|exponent| digits(exponent.strip_prefix(['+', '-', '−']).unwrap_or(exponent)))
    {
        rest = after;
    }
    // Prose joins a measurement to its unit with a no-break space.
    let unit = rest.strip_prefix([' ', '\u{a0}']).unwrap_or(rest);
    unit == "%" || (unit.chars().all(char::is_alphabetic) && unit.chars().count() <= MAX_UNIT)
}

/// What follows the digits `text` starts with, if it starts with any.
fn digits(text: &str) -> Option<&str> {
    let rest = text.trim_start_matches(|ch: char| ch.is_ascii_digit());
    (rest.len() < text.len()).then_some(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_have_optional_signs_separators_decimals_exponents_and_units() {
        for cell in [
            "0",
            "42",
            "+3",
            "-3",
            "−3",
            "1,234,567",
            "1_000",
            "3.14",
            "-1,234.5",
            "1e9",
            "2.5E-3",
            "6e+2",
            "98%",
            "98 %",
            "12ms",
            "12 ms",
            "12\u{a0}ms",
            "4.2 GiB",
            "7 µs",
            "1e9 bytes",
            "3e",
        ] {
            assert!(is_number(cell), "{cell:?} is a number");
        }
        for cell in [
            "",
            "-",
            "abc",
            "ms",
            ".5",
            "5.",
            "1,",
            ",1",
            "1,,2",
            "1.2.3",
            "v1",
            "10:30",
            "2026-12-10",
            "1/2",
            "#58",
            "$5",
            "0x1F",
            "12  ms",
            "12 ms ago",
            "12 m2",
            "5%%",
            "12 seconds",
            "--1",
            "1 234",
            "~5",
        ] {
            assert!(!is_number(cell), "{cell:?} is not a number");
        }
    }

    #[test]
    fn a_column_needs_two_body_cells_that_are_numbers_or_blanks() {
        assert!(is_numeric(["1", "2"]));
        assert!(is_numeric(["1", "-"]));
        assert!(is_numeric(["1", "", "-", "—", "n/a", " 2 ms "]));
        assert!(!is_numeric(["", "-", "—", "n/a"]));
        assert!(!is_numeric(["1", "2", "three"]));
        assert!(!is_numeric(["1", "none"]));
        assert!(!is_numeric(["1"]));
        assert!(!is_numeric([]));
    }
}
