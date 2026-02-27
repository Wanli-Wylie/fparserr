//! String replacement map — equivalent of Python `string_replace_map()` and
//! `StringReplaceDict`.
//!
//! Pre-processes a Fortran source line by substituting:
//! 1. String literals → `'_F2PY_STRING_CONSTANT_N_'`
//! 2. Real constants with exponents → `F2PY_REAL_CONSTANT_N_`
//! 3. Non-trivial parenthesised expressions → `(F2PY_EXPR_TUPLE_N)`
//!
//! The replacement map is reversible — calling [`StringReplaceMap::restore`]
//! on the substituted line recovers the original.

use std::collections::HashMap;

use regex::Regex;

use crate::lexer::parens::{splitparen, Segment};
use crate::lexer::strings::{splitquote, QuotePart};

/// Ordered replacement map that can reverse substitutions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StringReplaceMap {
    /// key → original value.
    map: HashMap<String, String>,
    /// Keys in insertion order (needed for correct `restore` ordering via
    /// `_f2py_findall`-style scanning).
    keys: Vec<String>,
}

/// Regex that finds all placeholder keys in a string, in left-to-right order.
fn f2py_findall(line: &str) -> Vec<String> {
    // Same pattern as Python `_f2py_findall`:
    // _F2PY_STRING_CONSTANT_\d+_ | F2PY_REAL_CONSTANT_\d+_ | F2PY_EXPR_TUPLE_\d+
    let re = Regex::new(
        r"(_F2PY_STRING_CONSTANT_\d+_|F2PY_REAL_CONSTANT_\d+_|F2PY_EXPR_TUPLE_\d+)",
    )
    .unwrap();
    re.find_iter(line).map(|m| m.as_str().to_string()).collect()
}

/// Returns `true` if `s` consists entirely of word characters (`[A-Za-z0-9_]`).
fn is_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Returns `true` if `s` consists entirely of word characters, or is empty.
fn is_simple_str(s: &str) -> bool {
    s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

impl StringReplaceMap {
    fn new() -> Self {
        Self {
            map: HashMap::new(),
            keys: Vec::new(),
        }
    }

    fn insert(&mut self, key: String, value: String) {
        if !self.map.contains_key(&key) {
            self.keys.push(key.clone());
        }
        self.map.insert(key, value);
    }

    fn get(&self, key: &str) -> Option<&String> {
        self.map.get(key)
    }

    /// Restore the original line by replacing all placeholders with their
    /// original values, processing keys in left-to-right order of occurrence
    /// (one replacement per match to avoid substring aliasing).
    pub fn restore(&self, line: &str) -> String {
        let mut result = line.to_string();
        for key in f2py_findall(&result) {
            if let Some(val) = self.map.get(&key) {
                result = result.replacen(&key, val, 1);
            }
        }
        result
    }

    /// Get the underlying map (for test assertions).
    pub fn as_map(&self) -> &HashMap<String, String> {
        &self.map
    }
}

/// Pre-process a Fortran source line by substituting string literals,
/// exponential real constants, and non-trivial parenthesised expressions
/// with unique placeholders.
///
/// Returns `(substituted_line, replacement_map)`.
///
/// `replacement_map.restore(&substituted_line)` recovers the original `line`.
pub fn string_replace_map(line: &str) -> (String, StringReplaceMap) {
    string_replace_map_inner(line, false)
}

fn string_replace_map_inner(line: &str, lower: bool) -> (String, StringReplaceMap) {
    let mut str_idx: usize = 0;
    let mut const_idx: usize = 0;
    let mut parens_idx: usize = 0;

    let mut string_map = StringReplaceMap::new();
    // Reverse map: original value → key (for deduplication).
    let mut rev_map: HashMap<String, String> = HashMap::new();

    // --- Phase 1: Replace string literals ---
    let sq = splitquote(line, None, lower);
    let mut items: Vec<String> = Vec::new();
    for part in &sq.parts {
        match part {
            QuotePart::Quoted(s) => {
                let inner = &s[1..s.len() - 1];
                if !is_simple_str(inner) {
                    if let Some(key) = rev_map.get(inner) {
                        // Reuse existing key.
                        let open = &s[..1];
                        let close = &s[s.len() - 1..];
                        items.push(format!("{open}{key}{close}"));
                    } else {
                        str_idx += 1;
                        let key = format!("_F2PY_STRING_CONSTANT_{str_idx}_");
                        string_map.insert(key.clone(), inner.to_string());
                        rev_map.insert(inner.to_string(), key.clone());
                        let open = &s[..1];
                        let close = &s[s.len() - 1..];
                        items.push(format!("{open}{key}{close}"));
                    }
                } else {
                    items.push(s.clone());
                }
            }
            QuotePart::Text(s) => {
                items.push(s.clone());
            }
        }
    }
    let mut newline: String = items.concat();

    // --- Phase 2: Replace exponential real constants ---
    // Pattern from Python: (?:[^\w.]|^)((\d+[.]\d*|\d*[.]\d+|\d+)[edED][+-]?\d+(_\w+)?)
    let exp_re = Regex::new(
        r"(?:[^\w.]|^)((\d+\.\d*|\d*\.\d+|\d+)[eEdD][+-]?\d+(_\w+)?)",
    )
    .unwrap();

    let mut const_keys: Vec<String> = Vec::new();
    // Collect all matches first to avoid borrow issues.
    let matches: Vec<String> = exp_re
        .captures_iter(&newline)
        .map(|cap| cap[1].to_string())
        .collect();

    for found in matches {
        if rev_map.contains_key(&found) {
            continue;
        }
        const_idx += 1;
        let key = format!("F2PY_REAL_CONSTANT_{const_idx}_");
        string_map.insert(key.clone(), found.clone());
        rev_map.insert(found.clone(), key.clone());
        const_keys.push(key);
    }
    // Apply replacements (all occurrences of each constant).
    for key in &const_keys {
        let val = string_map.get(key).unwrap().clone();
        newline = newline.replace(&val, key);
    }

    // --- Phase 3: Replace non-trivial parenthesised expressions ---
    let mut items2: Vec<String> = Vec::new();
    let mut expr_keys: Vec<String> = Vec::new();
    for seg in splitparen(&newline) {
        match seg {
            Segment::Paren(s) => {
                let inner = s[1..s.len() - 1].trim();
                if !is_name(inner) && !inner.is_empty() {
                    if let Some(key) = rev_map.get(inner) {
                        let open = &s[..1];
                        let close = &s[s.len() - 1..];
                        items2.push(format!("{open}{key}{close}"));
                    } else {
                        parens_idx += 1;
                        let key = format!("F2PY_EXPR_TUPLE_{parens_idx}");
                        string_map.insert(key.clone(), inner.to_string());
                        rev_map.insert(inner.to_string(), key.clone());
                        expr_keys.push(key.clone());
                        let open = &s[..1];
                        let close = &s[s.len() - 1..];
                        items2.push(format!("{open}{key}{close}"));
                    }
                } else {
                    items2.push(s);
                }
            }
            Segment::Text(s) => {
                items2.push(s);
            }
        }
    }

    // --- Phase 4: Resolve nested substitutions in map values ---
    for key in expr_keys.iter().chain(const_keys.iter()) {
        let entry = string_map.get(key).unwrap().clone();
        let included = f2py_findall(&entry);
        if !included.is_empty() {
            let mut resolved = entry;
            for inc_key in &included {
                if let Some(val) = string_map.get(inc_key.as_str()) {
                    resolved = resolved.replacen(inc_key, val, 1);
                }
            }
            string_map.map.insert(key.clone(), resolved);
        }
    }

    (items2.concat(), string_map)
}

// ---------------------------------------------------------------------------
// Tests — direct translations from test_splitline.py
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// Assert that `string_replace_map(input)` produces the expected
    /// substituted string and map, and that `restore()` recovers the original.
    fn assert_srm(input: &str, expected_line: &str, expected_map: &[(&str, &str)]) {
        let (got_line, got_map) = string_replace_map(input);
        assert_eq!(got_line, expected_line, "substituted line for {input:?}");

        let exp: HashMap<String, String> = expected_map
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        assert_eq!(got_map.as_map(), &exp, "map for {input:?}");

        // Reversibility.
        let restored = got_map.restore(&got_line);
        assert_eq!(restored, input, "restore round-trip for {input:?}");
    }

    #[test]
    fn srm_empty_parens() {
        assert_srm("a()", "a()", &[]);
    }

    #[test]
    fn srm_expression_tuple() {
        assert_srm(
            "a(b + c)",
            "a(F2PY_EXPR_TUPLE_1)",
            &[("F2PY_EXPR_TUPLE_1", "b + c")],
        );
    }

    #[test]
    fn srm_real_constant_d() {
        assert_srm(
            "0.5d0*a",
            "F2PY_REAL_CONSTANT_1_*a",
            &[("F2PY_REAL_CONSTANT_1_", "0.5d0")],
        );
    }

    #[test]
    fn srm_real_constant_leading_dot() {
        assert_srm(
            ".5d0*a",
            "F2PY_REAL_CONSTANT_1_*a",
            &[("F2PY_REAL_CONSTANT_1_", ".5d0")],
        );
    }

    #[test]
    fn srm_real_constant_e_minus() {
        assert_srm(
            "a + 1.0e-10*c",
            "a + F2PY_REAL_CONSTANT_1_*c",
            &[("F2PY_REAL_CONSTANT_1_", "1.0e-10")],
        );
    }

    #[test]
    fn srm_duplicate_real_constants() {
        assert_srm(
            "a + 1.0e-10*c + 1.0e-10*d",
            "a + F2PY_REAL_CONSTANT_1_*c + F2PY_REAL_CONSTANT_1_*d",
            &[("F2PY_REAL_CONSTANT_1_", "1.0e-10")],
        );
    }

    #[test]
    fn srm_two_different_constants() {
        assert_srm(
            "a + 1.0E-10*c + 1.0e-11*d",
            "a + F2PY_REAL_CONSTANT_1_*c + F2PY_REAL_CONSTANT_2_*d",
            &[
                ("F2PY_REAL_CONSTANT_1_", "1.0E-10"),
                ("F2PY_REAL_CONSTANT_2_", "1.0e-11"),
            ],
        );
    }

    #[test]
    fn srm_name_like_prefix_not_constant() {
        // "a1e-3" is preceded by a word char, so NOT matched as a constant.
        // "1e3" is matched.
        assert_srm(
            "a1e-3*1e3",
            "a1e-3*F2PY_REAL_CONSTANT_1_",
            &[("F2PY_REAL_CONSTANT_1_", "1e3")],
        );
    }

    #[test]
    fn srm_d_plus_exponent() {
        assert_srm(
            "3.0 - .32D+3",
            "3.0 - F2PY_REAL_CONSTANT_1_",
            &[("F2PY_REAL_CONSTANT_1_", ".32D+3")],
        );
    }

    #[test]
    fn srm_var_assignment() {
        assert_srm(
            "var=1.0d-3",
            "var=F2PY_REAL_CONSTANT_1_",
            &[("F2PY_REAL_CONSTANT_1_", "1.0d-3")],
        );
    }

    #[test]
    fn srm_kind_suffix_wp() {
        assert_srm(
            ".5e3_wp*a",
            "F2PY_REAL_CONSTANT_1_*a",
            &[("F2PY_REAL_CONSTANT_1_", ".5e3_wp")],
        );
    }

    #[test]
    fn srm_kind_suffix_with_dot() {
        assert_srm(
            "5.e+3_wp*a",
            "F2PY_REAL_CONSTANT_1_*a",
            &[("F2PY_REAL_CONSTANT_1_", "5.e+3_wp")],
        );
    }

    #[test]
    fn srm_mixed_parens_and_constants() {
        assert_srm(
            "IF(ABS( zds) <= 1.e-20_wp)   zds = 1.e-20_wp",
            "IF(F2PY_EXPR_TUPLE_1)   zds = F2PY_REAL_CONSTANT_1_",
            &[
                ("F2PY_EXPR_TUPLE_1", "ABS( zds) <= 1.e-20_wp"),
                ("F2PY_REAL_CONSTANT_1_", "1.e-20_wp"),
            ],
        );
    }

    #[test]
    fn srm_many_constants() {
        assert_srm(
            "1.e-1+2.e-1+3.e-1+4.e-1+5.e-1+6.e-1+7.e-1+8.e-1+9.e-1+1.1e-1+1.2e-2",
            "F2PY_REAL_CONSTANT_1_+F2PY_REAL_CONSTANT_2_+F2PY_REAL_CONSTANT_3_+\
             F2PY_REAL_CONSTANT_4_+F2PY_REAL_CONSTANT_5_+F2PY_REAL_CONSTANT_6_+\
             F2PY_REAL_CONSTANT_7_+F2PY_REAL_CONSTANT_8_+F2PY_REAL_CONSTANT_9_+\
             F2PY_REAL_CONSTANT_10_+F2PY_REAL_CONSTANT_11_",
            &[
                ("F2PY_REAL_CONSTANT_1_", "1.e-1"),
                ("F2PY_REAL_CONSTANT_2_", "2.e-1"),
                ("F2PY_REAL_CONSTANT_3_", "3.e-1"),
                ("F2PY_REAL_CONSTANT_4_", "4.e-1"),
                ("F2PY_REAL_CONSTANT_5_", "5.e-1"),
                ("F2PY_REAL_CONSTANT_6_", "6.e-1"),
                ("F2PY_REAL_CONSTANT_7_", "7.e-1"),
                ("F2PY_REAL_CONSTANT_8_", "8.e-1"),
                ("F2PY_REAL_CONSTANT_9_", "9.e-1"),
                ("F2PY_REAL_CONSTANT_10_", "1.1e-1"),
                ("F2PY_REAL_CONSTANT_11_", "1.2e-2"),
            ],
        );
    }

    #[test]
    fn srm_string_constant() {
        assert_srm(
            "'value = 1.0d-3'",
            "'_F2PY_STRING_CONSTANT_1_'",
            &[("_F2PY_STRING_CONSTANT_1_", "value = 1.0d-3")],
        );
    }

    #[test]
    fn srm_string_and_expr() {
        assert_srm(
            "Met(L:L) == '\\' .and. L <= MaxLen",
            "Met(F2PY_EXPR_TUPLE_1) == '_F2PY_STRING_CONSTANT_1_' .and. L <= MaxLen",
            &[
                ("_F2PY_STRING_CONSTANT_1_", "\\"),
                ("F2PY_EXPR_TUPLE_1", "L:L"),
            ],
        );
    }

    // -- StringReplaceDict (test_string_replace_dict) --

    #[test]
    fn replace_dict_basic() {
        let mut map = StringReplaceMap::new();
        assert!(map.as_map().is_empty());

        map.insert("F2PY_REAL_CONSTANT_1_".into(), "a_value".into());
        let result = map.restore("some text with F2PY_REAL_CONSTANT_1_");
        assert_eq!(result, "some text with a_value");

        map.insert("F2PY_EXPR_TUPLE_1".into(), "3 + 5".into());
        let result = map.restore("some text with F2PY_EXPR_TUPLE_1");
        assert_eq!(result, "some text with 3 + 5");

        map.insert(
            "_F2PY_STRING_CONSTANT_1_".into(),
            "blah = 0.01e+4".into(),
        );
        let result = map.restore("some text with _F2PY_STRING_CONSTANT_1_");
        assert_eq!(result, "some text with blah = 0.01e+4");

        // Test that TUPLE_11 doesn't alias TUPLE_1.
        map.insert("F2PY_EXPR_TUPLE_11".into(), "0.5d0*val".into());
        let result =
            map.restore("text with F2PY_EXPR_TUPLE_11 and F2PY_EXPR_TUPLE_1");
        assert_eq!(result, "text with 0.5d0*val and 3 + 5");
    }
}
