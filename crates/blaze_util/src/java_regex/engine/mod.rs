//! A port of `java.util.regex.Pattern` and `Matcher` (JDK 25.0.2) as a backtracking matcher:
//! Java's compiler builds Java's node graph and Java's `match` methods run it, over the text as
//! UTF-16 code units. It replaces the translation to the `regex` crate in
//! [`super::Pattern`] once its port of `RegExTest` passes (docs: regex-plan of the sweep).
// Java (JDK): java/util/regex/Pattern.java Pattern

use std::collections::HashMap;

pub(crate) mod ascii;
mod char_names;
pub(crate) mod grapheme;
pub(crate) mod matcher;
pub(crate) mod matcher_api;
mod nodes;
mod normalizer;
mod parser;
pub(crate) mod predicates;

use super::PatternSyntaxException;
pub(crate) use super::{
    CANON_EQ, CASE_INSENSITIVE, COMMENTS, DOTALL, LITERAL, MULTILINE, UNICODE_CASE,
    UNICODE_CHARACTER_CLASS, UNIX_LINES,
};

/// `Pattern.ALL_FLAGS`.
pub(crate) const ALL_FLAGS: i32 = CASE_INSENSITIVE
    | MULTILINE
    | DOTALL
    | UNICODE_CASE
    | CANON_EQ
    | UNIX_LINES
    | LITERAL
    | UNICODE_CHARACTER_CLASS
    | COMMENTS;

/// A compiled `java.util.regex.Pattern`.
#[derive(Debug)]
pub(crate) struct Pattern {
    pattern: String,
    /// The field `flags` (what serialization keeps).
    flags: i32,
    /// `flags0`, which `flags()` returns.
    flags0: i32,
    pub(crate) nodes: nodes::Nodes,
    pub(crate) root: nodes::NodeId,
    pub(crate) match_root: nodes::NodeId,
    pub(crate) capturing_group_count: usize,
    pub(crate) local_count: usize,
    pub(crate) local_tcn_count: usize,
    named_groups: HashMap<String, usize>,
}

impl Pattern {
    /// `Pattern.compile(regex, flags)`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.compile
    pub(crate) fn compile(regex: &str, flags: i32) -> Result<Pattern, PatternSyntaxException> {
        Pattern::compile_utf16(&regex.encode_utf16().collect::<Vec<u16>>(), flags)
    }

    /// `Pattern.compile(regex, flags)` of a pattern given as UTF-16 code units (it may hold lone
    /// surrogates, as a Java string can).
    pub(crate) fn compile_utf16(
        regex: &[u16],
        flags: i32,
    ) -> Result<Pattern, PatternSyntaxException> {
        let c = parser::compile(regex, flags)?;
        Ok(Pattern {
            pattern: String::from_utf16_lossy(regex),
            flags: c.flags,
            flags0: c.flags0,
            nodes: c.nodes,
            root: c.root,
            match_root: c.match_root,
            capturing_group_count: c.capturing_group_count,
            local_count: c.local_count,
            local_tcn_count: c.local_tcn_count,
            named_groups: c.named_groups,
        })
    }

    /// `pattern()`.
    pub(crate) fn pattern(&self) -> &str {
        &self.pattern
    }

    /// The field `flags`: the flags given to `compile` (with `UNICODE_CASE` added for
    /// `UNICODE_CHARACTER_CLASS`).
    pub(crate) fn compile_flags(&self) -> i32 {
        self.flags
    }

    /// `flags()`: `flags0`, with the top level's inline flags applied.
    // Java (JDK): java/util/regex/Pattern.java Pattern.flags
    pub(crate) fn flags(&self) -> i32 {
        self.flags0
    }

    /// The pattern as serialization recreates it: `readObject` compiles the pattern string
    /// with the field `flags`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.readObject
    pub(crate) fn serialized(&self) -> Pattern {
        Pattern::compile(&self.pattern, self.flags).expect("a pattern that compiled before")
    }

    /// `namedGroups()`.
    pub(crate) fn named_groups(&self) -> &HashMap<String, usize> {
        &self.named_groups
    }

    /// `matcher(input)` over UTF-16 code units.
    pub(crate) fn matcher(&self, input: Vec<u16>) -> matcher::Matcher<'_> {
        matcher::Matcher::new(self, input)
    }

    /// `matcher(input)` over a Rust string (encoded as UTF-16).
    pub(crate) fn matcher_str(&self, input: &str) -> matcher::Matcher<'_> {
        self.matcher(input.encode_utf16().collect())
    }

    /// `Pattern.matches(regex, input)`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.matches
    pub(crate) fn matches_static(
        regex: &str,
        input: &[u16],
    ) -> Result<bool, PatternSyntaxException> {
        let p = Pattern::compile(regex, 0)?;
        let mut m = p.matcher(input.to_vec());
        Ok(m.matches())
    }

    /// `split(input, limit)`.
    pub(crate) fn split(&self, input: &[u16], limit: i32) -> Vec<Vec<u16>> {
        self.split_impl(input, limit, false)
    }

    /// `splitWithDelimiters(input, limit)`.
    pub(crate) fn split_with_delimiters(&self, input: &[u16], limit: i32) -> Vec<Vec<u16>> {
        self.split_impl(input, limit, true)
    }

    // Java (JDK): java/util/regex/Pattern.java Pattern.split(CharSequence, int, boolean)
    fn split_impl(&self, input: &[u16], limit: i32, with_delimiters: bool) -> Vec<Vec<u16>> {
        let mut match_count = 0;
        let mut index = 0;
        let match_limited = limit > 0;
        let mut match_list: Vec<Vec<u16>> = Vec::new();
        let mut m = self.matcher(input.to_vec());
        // Add segments before each match found
        while m.find() {
            let (start, end) = (m.first as usize, m.last as usize);
            if !match_limited || match_count < limit - 1 {
                if index == 0 && index == start && start == end {
                    // no empty leading substring included for zero-width match
                    // at the beginning of the input char sequence.
                    continue;
                }
                match_list.push(input[index..start].to_vec());
                index = end;
                if with_delimiters {
                    match_list.push(input[start..index].to_vec());
                }
                match_count += 1;
            } else if match_count == limit - 1 {
                // last one
                match_list.push(input[index..].to_vec());
                index = end;
                match_count += 1;
            }
        }
        // If no match was found, return this
        if index == 0 {
            return vec![input.to_vec()];
        }
        // Add remaining segment
        if !match_limited || match_count < limit {
            match_list.push(input[index..].to_vec());
        }
        // Construct result
        let mut result_size = match_list.len();
        if limit == 0 {
            while result_size > 0 && match_list[result_size - 1].is_empty() {
                result_size -= 1;
            }
        }
        match_list.truncate(result_size);
        match_list
    }

    /// `splitAsStream(input)`, collected.
    // Java (JDK): java/util/regex/Pattern.java Pattern.splitAsStream
    pub(crate) fn split_as_stream(&self, input: &[u16]) -> Vec<Vec<u16>> {
        let mut out = Vec::new();
        let mut m = self.matcher(input.to_vec());
        let mut current = 0;
        if input.is_empty() {
            // If the input is an empty string then the result can only be a stream of the
            // input.
            out.push(Vec::new());
            return out;
        }
        let mut empty_element_count = 0;
        while m.find() {
            let next_element = &input[current..m.first as usize];
            current = m.last as usize;
            if !next_element.is_empty() {
                out.extend(std::iter::repeat_n(Vec::new(), empty_element_count));
                empty_element_count = 0;
                out.push(next_element.to_vec());
            } else if current > 0 {
                // no empty leading substring for zero-width match at the beginning of the
                // input
                empty_element_count += 1;
            }
        }
        // Consume last matching element; a terminal sequence of matching empty elements is
        // ignored.
        let next_element = &input[current..];
        if !next_element.is_empty() {
            out.extend(std::iter::repeat_n(Vec::new(), empty_element_count));
            out.push(next_element.to_vec());
        }
        out
    }

    /// `Pattern.quote(s)`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.quote
    pub(crate) fn quote(s: &str) -> String {
        let Some(mut slash_e_index) = s.find("\\E") else {
            return format!("\\Q{s}\\E");
        };
        let mut sb = String::with_capacity(s.len() * 2);
        sb.push_str("\\Q");
        let mut current = 0;
        loop {
            sb.push_str(&s[current..slash_e_index]);
            sb.push_str("\\E\\\\E\\Q");
            current = slash_e_index + 2;
            match s[current..].find("\\E") {
                Some(i) => slash_e_index = current + i,
                None => break,
            }
        }
        sb.push_str(&s[current..]);
        sb.push_str("\\E");
        sb
    }

    /// `asPredicate()`.
    pub(crate) fn as_predicate(&self) -> impl Fn(&[u16]) -> bool + '_ {
        move |s| self.matcher(s.to_vec()).find()
    }

    /// `asMatchPredicate()`.
    pub(crate) fn as_match_predicate(&self) -> impl Fn(&[u16]) -> bool + '_ {
        move |s| self.matcher(s.to_vec()).matches()
    }
}

#[cfg(test)]
mod compare_test;
#[cfg(test)]
mod regex_test;
#[cfg(test)]
mod regex_test_10;
#[cfg(test)]
mod regex_test_2;
#[cfg(test)]
mod regex_test_3;
#[cfg(test)]
mod regex_test_4;
#[cfg(test)]
mod regex_test_5;
#[cfg(test)]
mod regex_test_6;
#[cfg(test)]
mod regex_test_7;
#[cfg(test)]
mod regex_test_8;
#[cfg(test)]
mod regex_test_9;
#[cfg(test)]
mod tests;
