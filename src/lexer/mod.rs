//! Lexical analysis utilities for Fortran source.
//!
//! Rust equivalents of Python `fparser.common.splitline`:
//! - [`parens::splitparen`] — split a line by top-level parentheses/brackets
//! - [`strings::next_quote`] / [`strings::splitquote`] — split by quoted strings
//! - [`replace_map::string_replace_map`] — substitute strings, parens, and real
//!   constants with placeholders (reversible)

pub mod parens;
pub mod replace_map;
pub mod strings;
pub mod token;
