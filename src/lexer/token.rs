//! Logos-based token definitions for Fortran lexical analysis.
//!
//! Provides a [`FortranToken`] enum derived via `logos` that classifies
//! characters into token types used by [`super::parens::splitparen`] and
//! [`super::strings::splitquote`].

use std::ops::Range;

use logos::Logos;

/// Low-level token types for Fortran source line scanning.
///
/// Logos picks the longest match, so `SingleQuotedString` matches a complete
/// `'...'` including Fortran doubled-quote escaping. For unterminated strings,
/// logos produces an error which [`tokenize`] maps to `SingleQuote` /
/// `DoubleQuote`.
#[derive(Logos, Debug, Clone, Copy, PartialEq)]
pub enum FortranToken {
    /// A complete single-quoted string with Fortran doubled-quote escaping.
    /// E.g. `'hello'`, `'it''s'`, `''` (empty string).
    #[regex(r"'([^']|'')*'")]
    SingleQuotedString,

    /// A complete double-quoted string with Fortran doubled-quote escaping.
    /// E.g. `"hello"`, `"say ""hi"""`.
    #[regex(r#""([^"]|"")*""#)]
    DoubleQuotedString,

    /// A lone single-quote character (start of an unterminated string).
    /// Not matched directly by logos — synthesized in [`tokenize`] from
    /// error tokens.
    SingleQuote,

    /// A lone double-quote character (start of an unterminated string).
    /// Not matched directly by logos — synthesized in [`tokenize`] from
    /// error tokens.
    DoubleQuote,

    /// Opening parenthesis `(`.
    #[token("(")]
    LeftParen,

    /// Closing parenthesis `)`.
    #[token(")")]
    RightParen,

    /// Opening bracket `[`.
    #[token("[")]
    LeftBracket,

    /// Closing bracket `]`.
    #[token("]")]
    RightBracket,

    /// A backslash-escaped character pair (e.g. `\(`, `\\`).
    #[regex(r"\\.")]
    EscapedChar,

    /// A standalone backslash (at end of input, no following char to escape).
    #[token("\\")]
    Backslash,

    /// A run of characters that are not delimiters, quotes, or backslashes.
    #[regex("[^()\\[\\]'\"\\\\]+")]
    Text,
}

/// Tokenize `input` into a sequence of `(token, byte_range)` pairs.
///
/// When logos encounters an unterminated quoted string (e.g. `'hello`), it
/// consumes the entire remainder as one error span. This function splits
/// that error: emitting `SingleQuote`/`DoubleQuote` for the opening quote
/// byte, then re-tokenizing the rest of the error span to recover the
/// individual tokens within.
pub fn tokenize(input: &str) -> Vec<(FortranToken, Range<usize>)> {
    tokenize_offset(input, 0)
}

fn tokenize_offset(input: &str, base: usize) -> Vec<(FortranToken, Range<usize>)> {
    let mut result = Vec::new();
    let mut lexer = FortranToken::lexer(input);

    while let Some(tok_result) = lexer.next() {
        let span = lexer.span();
        let abs_span = span.start + base..span.end + base;

        match tok_result {
            Ok(tok) => result.push((tok, abs_span)),
            Err(()) => {
                let first_byte = input.as_bytes()[span.start];
                match first_byte {
                    b'\'' | b'"' => {
                        let tok = if first_byte == b'\'' {
                            FortranToken::SingleQuote
                        } else {
                            FortranToken::DoubleQuote
                        };
                        // Emit the lone quote character.
                        result.push((tok, abs_span.start..abs_span.start + 1));

                        // Re-tokenize the remainder of the error span.
                        if span.len() > 1 {
                            let remainder = &input[span.start + 1..span.end];
                            let offset = base + span.start + 1;
                            result.extend(tokenize_offset(remainder, offset));
                        }
                    }
                    _ => {
                        // Unknown error — emit as Text.
                        result.push((FortranToken::Text, abs_span));
                    }
                }
            }
        }
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenize_simple_string() {
        let tokens = tokenize("'hello'");
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].0, FortranToken::SingleQuotedString);
    }

    #[test]
    fn tokenize_unterminated_single() {
        let tokens = tokenize("'unterminated");
        assert_eq!(tokens.len(), 2);
        assert_eq!(tokens[0].0, FortranToken::SingleQuote);
        assert_eq!(tokens[0].1, 0..1);
        assert_eq!(tokens[1].0, FortranToken::Text);
        assert_eq!(tokens[1].1, 1..13);
    }

    #[test]
    fn tokenize_unterminated_double() {
        let tokens = tokenize(r#""unterminated"#);
        assert_eq!(tokens.len(), 2);
        assert_eq!(tokens[0].0, FortranToken::DoubleQuote);
        assert_eq!(tokens[0].1, 0..1);
        assert_eq!(tokens[1].0, FortranToken::Text);
    }

    #[test]
    fn tokenize_unterminated_with_parens() {
        // After the unterminated quote, parens should still be tokenized
        let tokens = tokenize("text 'hello(world)");
        let types: Vec<_> = tokens.iter().map(|(t, _)| *t).collect();
        assert_eq!(
            types,
            vec![
                FortranToken::Text,         // "text "
                FortranToken::SingleQuote,   // '
                FortranToken::Text,          // "hello"
                FortranToken::LeftParen,     // (
                FortranToken::Text,          // "world"
                FortranToken::RightParen,    // )
            ]
        );
    }

    #[test]
    fn tokenize_escaped_paren() {
        let tokens = tokenize(r"\(");
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].0, FortranToken::EscapedChar);
    }

    #[test]
    fn tokenize_parens_and_text() {
        let tokens = tokenize("a(b)");
        assert_eq!(
            tokens.iter().map(|(t, _)| *t).collect::<Vec<_>>(),
            vec![
                FortranToken::Text,
                FortranToken::LeftParen,
                FortranToken::Text,
                FortranToken::RightParen,
            ]
        );
    }

    #[test]
    fn tokenize_doubled_quotes() {
        let tokens = tokenize("'it''s fine'");
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].0, FortranToken::SingleQuotedString);
        assert_eq!(&"'it''s fine'"[tokens[0].1.clone()], "'it''s fine'");
    }

    #[test]
    fn tokenize_empty_string() {
        let tokens = tokenize("''");
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].0, FortranToken::SingleQuotedString);
    }

    #[test]
    fn tokenize_double_backslash() {
        let tokens = tokenize(r"\\");
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].0, FortranToken::EscapedChar);
    }

    #[test]
    fn tokenize_standalone_backslash() {
        let tokens = tokenize("\\");
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].0, FortranToken::Backslash);
    }

    #[test]
    fn tokenize_quoted_with_parens_inside() {
        let tokens = tokenize(r#""(""#);
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].0, FortranToken::DoubleQuotedString);
    }

    #[test]
    fn tokenize_lone_single_quote() {
        let tokens = tokenize("'");
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].0, FortranToken::SingleQuote);
        assert_eq!(tokens[0].1, 0..1);
    }

    #[test]
    fn tokenize_spans_are_correct() {
        // Verify that spans reference the original input correctly
        let input = "abc(1) 'hello'";
        let tokens = tokenize(input);
        for (_, span) in &tokens {
            let _slice = &input[span.clone()]; // must not panic
        }
        assert_eq!(&input[tokens[0].1.clone()], "abc");  // Text
        assert_eq!(&input[tokens[1].1.clone()], "(");    // LeftParen
        assert_eq!(&input[tokens[2].1.clone()], "1");    // Text
        assert_eq!(&input[tokens[3].1.clone()], ")");    // RightParen
        assert_eq!(&input[tokens[5].1.clone()], "'hello'"); // SingleQuotedString
    }
}
