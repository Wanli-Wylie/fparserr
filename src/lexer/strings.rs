//! Quote splitting — equivalent of Python `_next_quote()` and `splitquote()`.
//!
//! Splits a Fortran source line into quoted-string and non-quoted segments,
//! handling Fortran's doubled-quote escaping convention (`''` → `'`).
//!
//! The main loop of [`splitquote`] uses [`super::token::tokenize`] (logos)
//! for lexical classification. The `stopchar` continuation path still uses
//! [`next_quote`] directly since logos cannot start mid-string.

use crate::lexer::token::{tokenize, FortranToken};

/// A segment produced by [`splitquote`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuotePart {
    /// Non-quoted text.
    Text(String),
    /// A quoted string, including its delimiters.
    Quoted(String),
}

impl QuotePart {
    pub fn as_str(&self) -> &str {
        match self {
            QuotePart::Text(s) | QuotePart::Quoted(s) => s,
        }
    }
}

/// Find the position of the next quotation character in `line`, starting at
/// `start`.
///
/// If `quote_char` is `Some(c)`, only that character is searched for, and
/// Fortran doubled-quote escaping is respected (e.g. `''` inside a
/// single-quoted string is treated as an escaped quote, not a terminator).
///
/// If `quote_char` is `None`, both `'` and `"` are searched for (no escape
/// handling — we are looking for the *opening* quote).
///
/// Returns the byte index of the found quote, or `None`.
pub fn next_quote(line: &str, quote_char: Option<char>, start: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = start;

    while i < len {
        let ch = bytes[i] as char;
        let is_target = match quote_char {
            Some(q) => ch == q,
            None => ch == '\'' || ch == '"',
        };

        if is_target {
            // Inside a quoted string: doubled quotes are escapes.
            if quote_char.is_some() && i + 1 < len && bytes[i + 1] == bytes[i] {
                i += 2;
                continue;
            }
            return Some(i);
        }
        i += 1;
    }

    None
}

/// Result of [`splitquote`].
pub struct SplitQuoteResult {
    /// The line split into quoted / non-quoted parts.
    pub parts: Vec<QuotePart>,
    /// If a quoted string was opened but not closed, this is the opening
    /// quote character. `None` if all quotes are balanced.
    pub unterminated: Option<char>,
}

/// Split `line` into quoted and non-quoted segments.
///
/// `stopchar`: if the line is a continuation of a previous unterminated
/// quoted string, this is the quote character that will close it.
///
/// `lower`: if `true`, non-quoted text is lowercased.
pub fn splitquote(line: &str, stopchar: Option<char>, lower: bool) -> SplitQuoteResult {
    let apply_lower = |s: &str| -> String {
        if lower {
            s.to_lowercase()
        } else {
            s.to_string()
        }
    };

    let mut parts: Vec<QuotePart> = Vec::new();
    let mut pos: usize = 0;

    // Handle continuation of a previously unterminated quoted string.
    // Logos cannot start mid-string, so we use next_quote directly here.
    if let Some(stop) = stopchar {
        match next_quote(line, Some(stop), 0) {
            Some(end) => {
                // Include the closing quote character.
                parts.push(QuotePart::Quoted(line[..end + 1].to_string()));
                pos = end + 1;
            }
            None => {
                // Still no closing quote — entire line is part of the string.
                return SplitQuoteResult {
                    parts: vec![QuotePart::Quoted(line.to_string())],
                    unterminated: Some(stop),
                };
            }
        }
    }

    // Tokenize the remainder with logos.
    if pos >= line.len() {
        return SplitQuoteResult {
            parts,
            unterminated: None,
        };
    }

    let remainder = &line[pos..];
    let tokens = tokenize(remainder);
    let mut text_start: Option<usize> = None; // start of current text accumulation (in `line` coords)

    for (tok, span) in &tokens {
        // Convert span from remainder-relative to line-relative.
        let abs_start = span.start + pos;
        let abs_end = span.end + pos;

        match tok {
            FortranToken::SingleQuotedString | FortranToken::DoubleQuotedString => {
                // Flush accumulated text.
                if let Some(ts) = text_start {
                    parts.push(QuotePart::Text(apply_lower(&line[ts..abs_start])));
                    text_start = None;
                }
                parts.push(QuotePart::Quoted(line[abs_start..abs_end].to_string()));
            }

            FortranToken::SingleQuote | FortranToken::DoubleQuote => {
                // Unterminated string — flush text, then emit the rest
                // of the line as a single Quoted part.
                if let Some(ts) = text_start {
                    parts.push(QuotePart::Text(apply_lower(&line[ts..abs_start])));
                }
                // The unterminated string is from this quote to end of line.
                parts.push(QuotePart::Quoted(line[abs_start..].to_string()));
                let open_char = line.as_bytes()[abs_start] as char;
                return SplitQuoteResult {
                    parts,
                    unterminated: Some(open_char),
                };
            }

            // All other tokens are non-quoted text.
            _ => {
                if text_start.is_none() {
                    text_start = Some(abs_start);
                }
                // Text accumulation continues — the span extends to abs_end
                // but we don't need to track the end explicitly since we flush
                // when we hit a quote or end of tokens.
            }
        }
    }

    // Flush remaining accumulated text.
    if let Some(ts) = text_start {
        // Find the end of the last non-quote token.
        let last_end = tokens.last().map(|(_, s)| s.end + pos).unwrap_or(pos);
        parts.push(QuotePart::Text(apply_lower(&line[ts..last_end])));
    }

    SplitQuoteResult {
        parts,
        unterminated: None,
    }
}

/// Convenience: collect parts into a flat `Vec<String>`.
#[cfg(test)]
fn parts_to_strings(parts: &[QuotePart]) -> Vec<String> {
    parts.iter().map(|p| p.as_str().to_string()).collect()
}

// ---------------------------------------------------------------------------
// Tests — direct translations from test_splitline.py
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    // -- next_quote tests (test_next_quote) --

    #[test]
    fn next_quote_single() {
        assert_eq!(next_quote("hello 'andy'", None, 0), Some(6));
    }

    #[test]
    fn next_quote_double() {
        assert_eq!(next_quote(r#"hello "andy""#, None, 0), Some(6));
    }

    #[test]
    fn next_quote_specific_char() {
        assert_eq!(next_quote("hello 'andy'", Some('\''), 0), Some(6));
    }

    #[test]
    fn next_quote_start_offset() {
        assert_eq!(next_quote("hello 'andy'", Some('\''), 7), Some(11));
    }

    #[test]
    fn next_quote_wrong_char() {
        assert_eq!(next_quote("hello 'andy'", Some('"'), 0), None);
    }

    // -- splitquote tests (test_splitquote parametrized) --

    fn assert_splitquote(input: &str, expected_parts: &[&str], expected_unterm: Option<char>) {
        let result = splitquote(input, None, false);
        let got = parts_to_strings(&result.parts);
        let exp: Vec<String> = expected_parts.iter().map(|s| s.to_string()).collect();
        assert_eq!(got, exp, "splitquote({input:?}) parts");
        assert_eq!(
            result.unterminated, expected_unterm,
            "splitquote({input:?}) unterminated"
        );
    }

    #[test]
    fn sq_simple_double_quoted() {
        assert_splitquote(r#"PRINT *, "Hello""#, &["PRINT *, ", r#""Hello""#], None);
    }

    #[test]
    fn sq_simple_single_quoted() {
        assert_splitquote("PRINT *, 'Hello'", &["PRINT *, ", "'Hello'"], None);
    }

    #[test]
    fn sq_multiple_quoted_strings() {
        assert_splitquote(
            r#"PRINT *, "Hello", VAR, "World!""#,
            &["PRINT *, ", r#""Hello""#, ", VAR, ", r#""World!""#],
            None,
        );
    }

    #[test]
    fn sq_escaped_double_quotes() {
        assert_splitquote(
            r#"WRITE(*,*) "He said ""Hello""""#,
            &["WRITE(*,*) ", r#""He said ""Hello""""#],
            None,
        );
    }

    #[test]
    fn sq_escaped_single_quotes() {
        assert_splitquote(
            "WRITE(*,*) 'It''s fine'",
            &["WRITE(*,*) ", "'It''s fine'"],
            None,
        );
    }

    #[test]
    fn sq_both_types() {
        assert_splitquote(
            "PRINT *, \"A\", B, 'C'",
            &["PRINT *, ", "\"A\"", ", B, ", "'C'"],
            None,
        );
    }

    #[test]
    fn sq_adjacent_text() {
        assert_splitquote(r#"X="foo""bar""#, &["X=", r#""foo""bar""#], None);
    }

    #[test]
    fn sq_no_quoted_strings() {
        assert_splitquote("DO 10 I = 1, N", &["DO 10 I = 1, N"], None);
    }

    #[test]
    fn sq_quoted_at_start() {
        assert_splitquote(r#""abc" is a string"#, &[r#""abc""#, " is a string"], None);
    }

    #[test]
    fn sq_quoted_at_end() {
        assert_splitquote(r#"label = "xyz""#, &["label = ", r#""xyz""#], None);
    }

    #[test]
    fn sq_embedded_commas() {
        assert_splitquote(
            r#"DATA STR /"A,B,C"/"#,
            &["DATA STR /", r#""A,B,C""#, "/"],
            None,
        );
    }

    #[test]
    fn sq_character_kind_no_quotes() {
        assert_splitquote(
            "character(len=5, kind=1) :: foo",
            &["character(len=5, kind=1) :: foo"],
            None,
        );
    }

    #[test]
    fn sq_unterminated_double() {
        assert_splitquote(
            r#"PRINT *, "unterminated"#,
            &["PRINT *, ", r#""unterminated"#],
            Some('"'),
        );
    }

    #[test]
    fn sq_unterminated_single() {
        assert_splitquote(
            "PRINT *, 'unterminated",
            &["PRINT *, ", "'unterminated"],
            Some('\''),
        );
    }

    #[test]
    fn sq_unterminated_with_whitespace() {
        assert_splitquote(
            r#"PRINT *,    "still unterminated"#,
            &["PRINT *,    ", r#""still unterminated"#],
            Some('"'),
        );
    }

    #[test]
    fn sq_unterminated_only() {
        assert_splitquote(r#""oops"#, &[r#""oops"#], Some('"'));
    }

    #[test]
    fn sq_unterminated_with_content() {
        assert_splitquote(
            r#"VAR = "unterminated and more"#,
            &["VAR = ", r#""unterminated and more"#],
            Some('"'),
        );
    }

    #[test]
    fn sq_doubled_quotes_properly_terminated() {
        assert_splitquote(
            "PRINT *, 'He said, ''Hello!'''",
            &["PRINT *, ", "'He said, ''Hello!'''"],
            None,
        );
    }

    #[test]
    fn sq_string_with_exponent() {
        assert_splitquote("'value = 1.0d-3'", &["'value = 1.0d-3'"], None);
    }

    #[test]
    fn sq_empty_parens_no_quotes() {
        assert_splitquote("a()", &["a()"], None);
    }

    #[test]
    fn sq_empty_string_literal() {
        assert_splitquote(
            "print *, 'test', '', 'the end'",
            &["print *, ", "'test'", ", ", "''", ", ", "'the end'"],
            None,
        );
    }

    #[test]
    fn sq_single_quote_char_only() {
        assert_splitquote("'", &["'"], Some('\''));
    }

    #[test]
    fn sq_backslash_in_string() {
        assert_splitquote("'\\\\'", &["'\\\\'"], None);
    }

    // -- splitquote with stopchar tests (test_splitquote_with_stopchar) --

    fn assert_splitquote_stop(
        input: &str,
        stopchar: Option<char>,
        lower: bool,
        expected_parts: &[&str],
        expected_unterm: Option<char>,
    ) {
        let result = splitquote(input, stopchar, lower);
        let got = parts_to_strings(&result.parts);
        let exp: Vec<String> = expected_parts.iter().map(|s| s.to_string()).collect();
        assert_eq!(got, exp, "splitquote({input:?}, stop={stopchar:?}) parts");
        assert_eq!(
            result.unterminated, expected_unterm,
            "splitquote({input:?}, stop={stopchar:?}) unterminated"
        );
    }

    #[test]
    fn sq_stop_quote_at_end() {
        assert_splitquote_stop(
            "this is STILL a quote'",
            Some('\''),
            true,
            &["this is STILL a quote'"],
            None,
        );
    }

    #[test]
    fn sq_stop_doubled_then_close() {
        assert_splitquote_stop(
            "'' STILL a quote'",
            Some('\''),
            true,
            &["'' STILL a quote'"],
            None,
        );
    }

    #[test]
    fn sq_stop_close_then_text_lower() {
        assert_splitquote_stop(
            "'' STILL a', Quote",
            Some('\''),
            true,
            &["'' STILL a'", ", quote"],
            None,
        );
    }

    #[test]
    fn sq_stop_close_then_text_no_lower() {
        assert_splitquote_stop(
            "'' STILL a', Quote",
            Some('\''),
            false,
            &["'' STILL a'", ", Quote"],
            None,
        );
    }

    #[test]
    fn sq_stop_none_with_lower() {
        assert_splitquote_stop(
            "no quotes HERE",
            None,
            true,
            &["no quotes here"],
            None,
        );
    }

    #[test]
    fn sq_stop_single_quote_opens_new() {
        assert_splitquote_stop(
            "' no quotes HERE",
            Some('\''),
            true,
            &["'", " no quotes here"],
            None,
        );
    }

    #[test]
    fn sq_stop_continued_no_close() {
        assert_splitquote_stop(
            " no quotes HERE",
            Some('\''),
            true,
            &[" no quotes HERE"],
            Some('\''),
        );
    }

    #[test]
    fn sq_stop_close_then_new_unterminated_double() {
        assert_splitquote_stop(
            "'' STILL a', Quote, \"",
            Some('\''),
            false,
            &["'' STILL a'", ", Quote, ", "\""],
            Some('"'),
        );
    }

    #[test]
    fn sq_stop_new_quote_contains_other() {
        assert_splitquote_stop(
            " STILL a', Quote, \"old'",
            Some('\''),
            false,
            &[" STILL a'", ", Quote, ", "\"old'"],
            Some('"'),
        );
    }
}
