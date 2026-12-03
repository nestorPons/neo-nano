//! CSV view: one colour per column, in the spirit of VS Code's Rainbow CSV.
//!
//! This is a **view**, not a grammar: it is selected by the file extension
//! (`.csv`, `.tsv`, `.tab`, `.psv`) and it wins over a `.nanorc` grammar for the
//! same name, because the columns are the point of the file.
//!
//! - The delimiter comes from the extension and, for `.csv`, from the first
//!   non-empty line: a file full of `;` opens as a semicolon table instead of one
//!   long red column.
//! - Parsing is **per line and stateless**, exactly like the syntax highlighter:
//!   `"` opens a quoted field and `""` is an escaped quote inside it, so a comma
//!   inside quotes does not start a column. A quoted field that spans a line
//!   break (RFC 4180 allows it) is not tracked: the colour of the next line
//!   starts from column one again. Colouring degrades, editing never does.
//! - Only the field text is coloured; the separator keeps the terminal default,
//!   so column boundaries stay visible.
//! - Six hues of the terminal palette cycle every six columns. The bright half is
//!   not used: bright yellow disappears on a light background, and six adjacent
//!   hues already tell neighbours apart.

use std::path::Path;

use crate::syntax::{Colour, Span, SyntaxStyle};

/// Colours applied to columns, in order. Column `n` takes `PALETTE[n % 6]`, so
/// two columns six apart share a hue but adjacent ones never do.
pub const PALETTE: [Colour; 6] = [
    Colour::Red,
    Colour::Green,
    Colour::Yellow,
    Colour::Blue,
    Colour::Magenta,
    Colour::Cyan,
];

/// A table file's field separator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delimiter {
    Comma,
    Tab,
    Semicolon,
    Pipe,
}

impl Delimiter {
    pub fn char(self) -> char {
        match self {
            Delimiter::Comma => ',',
            Delimiter::Tab => '\t',
            Delimiter::Semicolon => ';',
            Delimiter::Pipe => '|',
        }
    }
}

/// The delimiter implied by the extension, if this file is a table at all.
/// `.txt` and everything else returns `None`: the CSV view never guesses.
pub fn for_name(name: &str) -> Option<Delimiter> {
    let extension = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "csv" => Some(Delimiter::Comma),
        "tsv" | "tab" => Some(Delimiter::Tab),
        "psv" => Some(Delimiter::Pipe),
        _ => None,
    }
}

/// [`for_name`], refined by the first non-empty line: a `.csv` written with `;`
/// or tabs is read as that table, while `.tsv`/`.psv` keep their own separator.
/// No sample, an empty file or a single-column line keeps the extension default.
pub fn detect(name: &str, sample: &str) -> Option<Delimiter> {
    let default = for_name(name)?;
    if default != Delimiter::Comma {
        return Some(default);
    }
    let Some(first) = sample.lines().find(|line| !line.trim().is_empty()) else {
        return Some(default);
    };
    let mut best = default;
    let mut best_count = count(first, default.char());
    for candidate in [Delimiter::Semicolon, Delimiter::Tab] {
        let count = count(first, candidate.char());
        if count > best_count {
            best = candidate;
            best_count = count;
        }
    }
    Some(best)
}

/// How many times `delimiter` appears outside quotes on this line.
fn count(line: &str, delimiter: char) -> usize {
    let mut fields = 0usize;
    scan(line, delimiter, |_, _, _| fields += 1);
    fields.saturating_sub(1)
}

/// Spans for one line of a table, in char offsets: each field gets the colour of
/// its column, separators are left plain. A line over [`MAX_LINE`] is plain, like
/// the syntax highlighter, so a huge single line cannot stall a redraw.
pub fn spans(line: &str, delimiter: char, limit: usize) -> Vec<Span> {
    if line.is_empty() || line.chars().count() > limit {
        return Vec::new();
    }
    let mut spans = Vec::new();
    scan(line, delimiter, |start, end, column| {
        if end > start {
            spans.push(Span {
                start,
                end,
                style: SyntaxStyle {
                    foreground: Some(PALETTE[column % PALETTE.len()]),
                    ..SyntaxStyle::default()
                },
            });
        }
    });
    spans
}

/// Walk one line field by field, calling `on_field(start, end, column)` with char
/// offsets and the zero-based column. Quote handling is the whole RFC 4180 line
/// syntax: `"` opens or closes a field, `""` inside one is an escaped quote, and
/// a separator inside quotes is text.
fn scan(line: &str, delimiter: char, mut on_field: impl FnMut(usize, usize, usize)) {
    let mut column = 0;
    let mut start = 0;
    let mut index = 0;
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' if in_quotes => {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    index += 2;
                    continue;
                }
                in_quotes = false;
                index += 1;
            }
            '"' => {
                in_quotes = true;
                index += 1;
            }
            ch if ch == delimiter && !in_quotes => {
                on_field(start, index, column);
                column += 1;
                index += 1;
                start = index;
            }
            _ => index += 1,
        }
    }
    on_field(start, index, column);
}

#[cfg(test)]
mod tests {
    use super::{Delimiter, PALETTE, count, detect, for_name, spans};
    use crate::syntax::{Colour, MAX_LINE};

    fn fields(line: &str, delimiter: char) -> Vec<(String, Option<Colour>)> {
        spans(line, delimiter, MAX_LINE)
            .into_iter()
            .map(|span| {
                (
                    line.chars()
                        .skip(span.start)
                        .take(span.end - span.start)
                        .collect(),
                    span.style.foreground,
                )
            })
            .collect()
    }

    #[test]
    fn the_extension_decides_which_files_are_tables() {
        assert_eq!(for_name("data.csv"), Some(Delimiter::Comma));
        assert_eq!(for_name("DATA.CSV"), Some(Delimiter::Comma));
        assert_eq!(for_name("data.tsv"), Some(Delimiter::Tab));
        assert_eq!(for_name("data.tab"), Some(Delimiter::Tab));
        assert_eq!(for_name("data.psv"), Some(Delimiter::Pipe));
        assert_eq!(for_name("notes.txt"), None);
        assert_eq!(for_name("archive.csv.bak"), None);
        assert_eq!(for_name("csv"), None);
    }

    #[test]
    fn every_column_gets_its_own_colour_and_the_separators_stay_plain() {
        let spans = spans("a,b,c", ',', MAX_LINE);
        assert_eq!(
            spans
                .iter()
                .map(|span| (span.start, span.end))
                .collect::<Vec<_>>(),
            vec![(0, 1), (2, 3), (4, 5)]
        );
        let colours: Vec<_> = spans
            .iter()
            .filter_map(|span| span.style.foreground)
            .collect();
        assert_eq!(colours, PALETTE[..3].to_vec());
    }

    #[test]
    fn a_separator_inside_quotes_does_not_start_a_column() {
        assert_eq!(
            fields("\"a,b\",c", ','),
            vec![
                ("\"a,b\"".to_string(), Some(PALETTE[0])),
                ("c".to_string(), Some(PALETTE[1])),
            ]
        );
    }

    #[test]
    fn an_escaped_quote_stays_inside_the_field() {
        assert_eq!(
            fields("\"a\"\"b\",c", ','),
            vec![
                ("\"a\"\"b\"".to_string(), Some(PALETTE[0])),
                ("c".to_string(), Some(PALETTE[1])),
            ]
        );
    }

    #[test]
    fn columns_cycle_every_palette_length() {
        let line = (0..PALETTE.len() + 1)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let spans = spans(&line, ',', MAX_LINE);
        assert_eq!(spans.len(), PALETTE.len() + 1);
        assert_eq!(
            spans[PALETTE.len()].style.foreground,
            Some(PALETTE[0]),
            "the column after the palette repeats the first hue"
        );
    }

    #[test]
    fn empty_fields_are_skipped_but_keep_their_column() {
        let line = "a,,c";
        let spans = spans(line, ',', MAX_LINE);
        assert_eq!(spans.len(), 2, "the empty middle field draws nothing");
        assert_eq!(spans[1].start, 3);
        assert_eq!(spans[1].style.foreground, Some(PALETTE[2]));
    }

    #[test]
    fn tabs_and_semicolons_are_delimiters_too() {
        assert_eq!(fields("a\tb", '\t').len(), 2);
        assert_eq!(fields("a;b", ';').len(), 2);
        assert_eq!(fields("a|b", '|').len(), 2);
        assert_eq!(fields("a;b", ',').len(), 1);
    }

    #[test]
    fn a_csv_with_semicolons_opens_as_a_semicolon_table() {
        assert_eq!(detect("data.csv", "a;b;c"), Some(Delimiter::Semicolon));
        assert_eq!(detect("data.csv", "a\tb\tc"), Some(Delimiter::Tab));
        assert_eq!(detect("data.csv", "a,b,c"), Some(Delimiter::Comma));
        // The extension wins when it is already unambiguous.
        assert_eq!(detect("data.tsv", "a;b"), Some(Delimiter::Tab));
        assert_eq!(detect("data.psv", "a,b"), Some(Delimiter::Pipe));
        assert_eq!(detect("notes.txt", "a;b"), None);
    }

    #[test]
    fn detection_ignores_separators_inside_quotes_and_can_be_empty() {
        assert_eq!(count("\"a;b\";c", ';'), 1);
        assert_eq!(count("\"a\"\"b\";c", ';'), 1);
        assert_eq!(detect("data.csv", ""), Some(Delimiter::Comma));
        assert_eq!(detect("data.csv", "\n\n"), Some(Delimiter::Comma));
        assert_eq!(
            detect("data.csv", "only one column"),
            Some(Delimiter::Comma)
        );
    }

    #[test]
    fn a_huge_line_and_an_empty_line_have_no_spans() {
        assert!(spans("", ',', MAX_LINE).is_empty());
        let line = "a,".repeat(MAX_LINE);
        assert!(spans(&line, ',', MAX_LINE).is_empty());
    }
}
