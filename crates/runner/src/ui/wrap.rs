//! Lines broken between words to fit the terminal, which would break them anywhere.

use console::Term;
use textwrap::core::display_width;
use textwrap::{Options, WordSeparator, WordSplitter, WrapAlgorithm};

/// The narrowest a line gets.
const LEAST: usize = 20;

/// `text` for the person, each of its lines broken to fit `term`; as it is where that's no terminal.
pub(crate) fn fitted(text: &str, term: &Term) -> String {
    let cols = term.size_checked().filter(|_| term.is_term());
    cols.map_or_else(|| text.to_string(), |(_, cols)| fit(text, cols.into()))
}

/// Each line of `text`, broken to fit `cols` columns.
pub(super) fn fit(text: &str, cols: usize) -> String {
    let lines: Vec<String> = text.split('\n').flat_map(|l| wrap(l, cols)).collect();
    lines.join("\n")
}

/// `lines` from an agent's terminal, quoted: each after a rule, and broken to fit the terminal with
/// a column to spare (to `most` columns where it isn't one).
pub(crate) fn quoted<'a>(lines: impl IntoIterator<Item = &'a str>, most: usize) -> String {
    let term = Term::stdout();
    let cols = term.size_checked().filter(|_| term.is_term());
    let fits = cols.map_or(most, |(_, cols)| {
        usize::from(cols).saturating_sub(5).min(most)
    });
    quote_to(lines, fits)
}

/// `lines` quoted, each broken to fit `cols` columns. What's only a rule or a frame, with no letter
/// or digit, isn't worth a line.
pub(super) fn quote_to<'a>(lines: impl IntoIterator<Item = &'a str>, cols: usize) -> String {
    lines
        .into_iter()
        .flat_map(|line| wrap(line, cols))
        .filter(|line| line.chars().any(char::is_alphanumeric))
        .map(|line| format!("  │ {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `line` in lines of `cols` columns at most: broken between words, and in one only where it's
/// longer than a line. They go on where its words began: after its spaces, and a mark (✓).
pub(super) fn wrap(line: &str, cols: usize) -> Vec<String> {
    let words = line.trim_start();
    let mark = words.split(' ').next().map_or(0, display_width) == 1;
    let indent = line.len() - words.len() + if mark { 2 } else { 0 };
    let cols = cols.max(LEAST);
    let indent = " ".repeat(indent.min(cols / 2));
    let options = Options::new(cols)
        .subsequent_indent(&indent)
        .word_separator(WordSeparator::AsciiSpace)
        .word_splitter(WordSplitter::NoHyphenation)
        .wrap_algorithm(WrapAlgorithm::FirstFit);
    let lines = textwrap::wrap(line, options);
    lines
        .into_iter()
        .map(|l| l.trim_end().to_string())
        .collect()
}
