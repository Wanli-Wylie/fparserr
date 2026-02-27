//! Parenthesis splitting — equivalent of Python `splitparen()`.
//!
//! Splits a Fortran source line into top-level parenthesised and
//! non-parenthesised segments, respecting nested parens, brackets,
//! quoted strings, and backslash escapes.
//!
//! Internally uses [`super::token::tokenize`] (logos) for lexical
//! classification, then walks the token stream tracking paren depth.

use crate::lexer::token::{tokenize, FortranToken};

/// A segment produced by [`splitparen`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    /// Text outside any parenthesised group.
    Text(String),
    /// A parenthesised or bracketed group, including its delimiters.
    Paren(String),
}

impl Segment {
    pub fn as_str(&self) -> &str {
        match self {
            Segment::Text(s) | Segment::Paren(s) => s,
        }
    }
}

/// Split `line` into top-level parenthesised and non-parenthesised parts.
///
/// Parentheses `(` `)` and brackets `[` `]` are matched as pairs.
/// Quoted strings (single or double) and backslash-escaped characters
/// are respected — delimiters inside them are not treated as grouping.
///
/// # Examples
///
/// ```
/// use fparserr::lexer::parens::{splitparen, Segment::*};
/// let parts = splitparen("a(b) = b(x,y(1))");
/// assert_eq!(parts, vec![
///     Text("a".into()),
///     Paren("(b)".into()),
///     Text(" = b".into()),
///     Paren("(x,y(1))".into()),
/// ]);
/// ```
pub fn splitparen(line: &str) -> Vec<Segment> {
    let tokens = tokenize(line);
    let mut items: Vec<Segment> = Vec::new();
    // Byte position where the current segment started.
    let mut start: usize = 0;
    // Stack of expected closing delimiters.
    let mut stack: Vec<char> = Vec::new();

    for (tok, span) in &tokens {
        match tok {
            // Unterminated quote — treat everything from here to end as text,
            // matching Python splitparen's inside_quotes_char behavior.
            FortranToken::SingleQuote | FortranToken::DoubleQuote => {
                break;
            }

            // Opening delimiter.
            FortranToken::LeftParen | FortranToken::LeftBracket => {
                if stack.is_empty() {
                    // Flush preceding text.
                    let text = &line[start..span.start];
                    if !text.is_empty() {
                        items.push(Segment::Text(text.to_string()));
                    }
                    start = span.start;
                }
                let closing = match tok {
                    FortranToken::LeftParen => ')',
                    FortranToken::LeftBracket => ']',
                    _ => unreachable!(),
                };
                stack.push(closing);
            }

            // Closing delimiter.
            FortranToken::RightParen | FortranToken::RightBracket => {
                let ch = match tok {
                    FortranToken::RightParen => ')',
                    FortranToken::RightBracket => ']',
                    _ => unreachable!(),
                };
                if !stack.is_empty() && stack.last() == Some(&ch) {
                    stack.pop();
                    if stack.is_empty() {
                        items.push(Segment::Paren(line[start..span.end].to_string()));
                        start = span.end;
                    }
                }
            }

            // Everything else: quoted strings, escaped chars, text, backslash.
            // These are part of the current segment — nothing to do.
            _ => {}
        }
    }

    // Leftover text.
    if start < line.len() {
        items.push(Segment::Text(line[start..].to_string()));
    }

    items
}

/// Collect segments into a flat `Vec<String>` (for compact test assertions).
#[cfg(test)]
fn segments_to_strings(segs: &[Segment]) -> Vec<String> {
    segs.iter().map(|s| s.as_str().to_string()).collect()
}

// ---------------------------------------------------------------------------
// Tests — direct translations of Python `test_splitparen()` in
// fparser/src/fparser/common/tests/test_splitline.py
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// Helper: assert that `splitparen(input)` produces the expected list of
    /// string slices (ignoring Segment variant for brevity).
    fn assert_split(input: &str, expected: &[&str]) {
        let got = splitparen(input);
        let got_strs = segments_to_strings(&got);
        let exp: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
        assert_eq!(got_strs, exp, "splitparen({input:?})");
    }

    #[test]
    fn simple_no_parens() {
        assert_split("abc", &["abc"]);
    }

    #[test]
    fn single_paren_group() {
        assert_split("abc(1)", &["abc", "(1)"]);
    }

    #[test]
    fn paren_with_trailing_text() {
        assert_split("abc(1) xyz", &["abc", "(1)", " xyz"]);
    }

    #[test]
    fn nested_parens_and_multiple_groups() {
        assert_split(
            "a(b) = b(x,y(1)) b((a))",
            &["a", "(b)", " = b", "(x,y(1))", " b", "((a))"],
        );
    }

    #[test]
    fn backslash_escaped_parens() {
        assert_split(
            r"a(b) = b(x,y(1)) b\((a)\)",
            &["a", "(b)", " = b", "(x,y(1))", " b\\(", "(a)", "\\)"],
        );
    }

    #[test]
    fn square_brackets_simple() {
        assert_split("abc[1]", &["abc", "[1]"]);
    }

    #[test]
    fn square_brackets_multiple_items() {
        assert_split("abc[1,2,3]", &["abc", "[1,2,3]"]);
    }

    #[test]
    fn mixed_brackets_and_parens() {
        assert_split(
            "a[b] = b[x,y(1)] b((a))",
            &["a", "[b]", " = b", "[x,y(1)]", " b", "((a))"],
        );
    }

    #[test]
    fn mixed_brackets_with_backslash_escapes() {
        assert_split(
            r"a[b] = b[x,y(1)] b\((a)\)",
            &["a", "[b]", " = b", "[x,y(1)]", " b\\(", "(a)", "\\)"],
        );
    }

    #[test]
    fn array_constructor_double_quoted_strings() {
        assert_split(
            r#"integer a(3) = (/"a", "b", "c"/)"#,
            &["integer a", "(3)", " = ", r#"(/"a", "b", "c"/)"#],
        );
    }

    #[test]
    fn character_with_special_chars_in_strings() {
        assert_split(
            r#"character(len=40) :: a(3) = (/"a[),", ",b,[(", "c,][)("/)"#,
            &[
                "character",
                "(len=40)",
                " :: a",
                "(3)",
                " = ",
                r#"(/"a[),", ",b,[(", "c,][)("/)"#,
            ],
        );
    }

    #[test]
    fn bracket_array_constructor() {
        assert_split(
            r#"integer a(3) = ["a", "b", "c"]"#,
            &["integer a", "(3)", " = ", r#"["a", "b", "c"]"#],
        );
    }

    #[test]
    fn bracket_char_array_with_special_chars() {
        assert_split(
            r#"character(len=40) :: a(3) = ["a[),", ",b,[(", "c,][)("]"#,
            &[
                "character",
                "(len=40)",
                " :: a",
                "(3)",
                " = ",
                r#"["a[),", ",b,[(", "c,][)("]"#,
            ],
        );
    }

    #[test]
    fn backslash_escapes_complex() {
        // Python: a(1),b\((2,3),c\\((1)),c"("
        assert_split(
            r#"a(1),b\((2,3),c\\((1)),c"(""#,
            &["a", "(1)", r#",b\("#, "(2,3)", r#",c\\"#, "((1))", r#",c"(""#],
        );
    }
}
