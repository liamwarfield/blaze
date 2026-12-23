//! The rest of `java.util.regex.Matcher`'s API (JDK 25.0.2) on the engine's [`Matcher`]:
//! replacement, named groups, `toMatchResult`, `results`, region bounds, `hitEnd` and
//! `toString`. Strings are UTF-16 code units, as Java's are.
//!
//! PORT: `modCount` and `ConcurrentModificationException` are not ported: a replacer gets the
//! matcher as a shared borrow and cannot change it, and `results()` holds the matcher mutably
//! borrowed, so the modifications Java detects at run time do not compile.
// Java (JDK): java/util/regex/Matcher.java Matcher

use std::collections::HashMap;

use super::Pattern;
use super::matcher::{Matcher, MatcherError};

/// `MatchResult` as `toMatchResult()` returns it (`Matcher.ImmutableMatchResult`).
// Java (JDK): java/util/regex/Matcher.java Matcher.ImmutableMatchResult
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MatchResult {
    first: i32,
    last: i32,
    group_count: usize,
    groups: Vec<i32>,
    /// The text from `minStart` to `maxEnd` (`None` without a match).
    text: Option<Vec<u16>>,
    named_groups: HashMap<String, usize>,
    min_start: i32,
}

impl MatchResult {
    fn check_match(&self) -> Result<(), MatcherError> {
        if !self.has_match() {
            return Err(MatcherError::IllegalState("No match found"));
        }
        Ok(())
    }

    fn check_group(&self, group: i32) -> Result<(), MatcherError> {
        if group < 0 || group > self.group_count as i32 {
            return Err(MatcherError::IndexOutOfBounds(format!("No group {group}")));
        }
        Ok(())
    }

    /// `start()`.
    pub(crate) fn start(&self) -> Result<i32, MatcherError> {
        self.check_match()?;
        Ok(self.first)
    }

    /// `start(group)`.
    pub(crate) fn start_of(&self, group: i32) -> Result<i32, MatcherError> {
        self.check_match()?;
        self.check_group(group)?;
        Ok(self.groups[group as usize * 2])
    }

    /// `end()`.
    pub(crate) fn end(&self) -> Result<i32, MatcherError> {
        self.check_match()?;
        Ok(self.last)
    }

    /// `end(group)`.
    pub(crate) fn end_of(&self, group: i32) -> Result<i32, MatcherError> {
        self.check_match()?;
        self.check_group(group)?;
        Ok(self.groups[group as usize * 2 + 1])
    }

    /// `groupCount()`.
    pub(crate) fn group_count(&self) -> usize {
        self.group_count
    }

    /// `group(group)`.
    pub(crate) fn group(&self, group: i32) -> Result<Option<Vec<u16>>, MatcherError> {
        self.check_match()?;
        self.check_group(group)?;
        let (s, e) = (
            self.groups[group as usize * 2],
            self.groups[group as usize * 2 + 1],
        );
        if s == -1 || e == -1 {
            return Ok(None);
        }
        let text = self.text.as_ref().expect("the text of a match");
        Ok(Some(
            text[(s - self.min_start) as usize..(e - self.min_start) as usize].to_vec(),
        ))
    }

    /// `namedGroups()`.
    pub(crate) fn named_groups(&self) -> &HashMap<String, usize> {
        &self.named_groups
    }

    /// `hasMatch()`.
    pub(crate) fn has_match(&self) -> bool {
        self.first >= 0
    }
}

/// `Matcher.quoteReplacement(s)`.
// Java (JDK): java/util/regex/Matcher.java Matcher.quoteReplacement
pub(crate) fn quote_replacement(s: &[u16]) -> Vec<u16> {
    let (bs, dollar) = ('\\' as u16, '$' as u16);
    if !s.contains(&bs) && !s.contains(&dollar) {
        return s.to_vec();
    }
    let mut sb = Vec::with_capacity(s.len() * 2);
    for &c in s {
        if c == bs || c == dollar {
            sb.push(bs);
        }
        sb.push(c);
    }
    sb
}

/// `StringBuilder.append(CharSequence s, int start, int end)`.
fn append_range(sb: &mut Vec<u16>, text: &[u16], start: i32, end: i32) -> Result<(), MatcherError> {
    if start < 0 || start > end || end as usize > text.len() {
        return Err(MatcherError::IndexOutOfBounds(format!(
            "Range [{start}, {end}) out of bounds for length {}",
            text.len()
        )));
    }
    sb.extend_from_slice(&text[start as usize..end as usize]);
    Ok(())
}

impl<'p> Matcher<'p> {
    /// `pattern()`.
    pub(crate) fn pattern(&self) -> &'p Pattern {
        self.pattern
    }

    /// `hasMatch()`.
    pub(crate) fn has_match(&self) -> bool {
        self.first >= 0
    }

    /// `namedGroups()`.
    pub(crate) fn named_groups(&self) -> &'p HashMap<String, usize> {
        self.pattern.named_groups()
    }

    // Java (JDK): java/util/regex/Matcher.java Matcher.minStart
    fn min_start(&self) -> i32 {
        let mut r = self.text.len() as i32;
        for group in 0..=self.group_count() {
            let start = self.groups[group * 2];
            if start >= 0 {
                r = r.min(start);
            }
        }
        r
    }

    // Java (JDK): java/util/regex/Matcher.java Matcher.maxEnd
    fn max_end(&self) -> i32 {
        let mut r = 0;
        for group in 0..=self.group_count() {
            let end = self.groups[group * 2 + 1];
            if end >= 0 {
                r = r.max(end);
            }
        }
        r
    }

    /// `toMatchResult()`.
    // Java (JDK): java/util/regex/Matcher.java Matcher.toMatchResult
    pub(crate) fn to_match_result(&self) -> MatchResult {
        let (min_start, captured_text) = if self.has_match() {
            let min_start = self.min_start();
            (
                min_start,
                Some(self.text[min_start as usize..self.max_end() as usize].to_vec()),
            )
        } else {
            (-1, None)
        };
        MatchResult {
            first: self.first,
            last: self.last,
            group_count: self.group_count(),
            groups: self.groups.clone(),
            text: captured_text,
            named_groups: self.named_groups().clone(),
            min_start,
        }
    }

    /// `usePattern(newPattern)`.
    // Java (JDK): java/util/regex/Matcher.java Matcher.usePattern
    pub(crate) fn use_pattern(&mut self, new_pattern: &'p Pattern) {
        self.pattern = new_pattern;
        self.groups = vec![-1; new_pattern.capturing_group_count * 2];
        self.locals = vec![-1; new_pattern.local_count];
        self.locals_pos = vec![None; new_pattern.local_tcn_count];
    }

    /// `reset(input)`.
    // Java (JDK): java/util/regex/Matcher.java Matcher.reset(CharSequence)
    pub(crate) fn reset_input(&mut self, input: Vec<u16>) {
        self.text = input;
        self.reset();
    }

    /// `getMatchedGroupIndex(name)`.
    // Java (JDK): java/util/regex/Matcher.java Matcher.getMatchedGroupIndex
    fn get_matched_group_index(&self, name: &str) -> Result<usize, MatcherError> {
        if !self.has_match() {
            return Err(MatcherError::IllegalState("No match found"));
        }
        match self.named_groups().get(name) {
            Some(&number) => Ok(number),
            None => Err(MatcherError::IllegalArgument(format!(
                "No group with name <{name}>"
            ))),
        }
    }

    /// `start(name)`.
    pub(crate) fn start_by_name(&self, name: &str) -> Result<i32, MatcherError> {
        Ok(self.groups[self.get_matched_group_index(name)? * 2])
    }

    /// `end(name)`.
    pub(crate) fn end_by_name(&self, name: &str) -> Result<i32, MatcherError> {
        Ok(self.groups[self.get_matched_group_index(name)? * 2 + 1])
    }

    /// `group(name)`.
    // Java (JDK): java/util/regex/Matcher.java Matcher.group(String)
    pub(crate) fn group_by_name(&self, name: &str) -> Result<Option<Vec<u16>>, MatcherError> {
        let group = self.get_matched_group_index(name)?;
        let (s, e) = (self.groups[group * 2], self.groups[group * 2 + 1]);
        if s == -1 || e == -1 {
            return Ok(None);
        }
        Ok(Some(self.text[s as usize..e as usize].to_vec()))
    }

    /// `appendReplacement(sb, replacement)`.
    // Java (JDK): java/util/regex/Matcher.java Matcher.appendReplacement
    pub(crate) fn append_replacement(
        &mut self,
        sb: &mut Vec<u16>,
        replacement: &[u16],
    ) -> Result<(), MatcherError> {
        if !self.has_match() {
            return Err(MatcherError::IllegalState("No match found"));
        }
        let cur_len = sb.len();
        let result = append_range(sb, &self.text, self.last_append_position, self.first)
            .and_then(|()| self.append_expanded_replacement(sb, replacement));
        if let Err(e) = result {
            if matches!(e, MatcherError::IllegalArgument(_)) {
                sb.truncate(cur_len);
            }
            return Err(e);
        }
        self.last_append_position = self.last;
        Ok(())
    }

    /// `appendExpandedReplacement(app, replacement)`.
    // Java (JDK): java/util/regex/Matcher.java Matcher.appendExpandedReplacement
    fn append_expanded_replacement(
        &self,
        app: &mut Vec<u16>,
        replacement: &[u16],
    ) -> Result<(), MatcherError> {
        use MatcherError::IllegalArgument;
        let is_digit = |c: u16| (u16::from(b'0')..=u16::from(b'9')).contains(&c);
        let mut cursor = 0;
        while cursor < replacement.len() {
            let mut next_char = replacement[cursor];
            if next_char == '\\' as u16 {
                cursor += 1;
                if cursor == replacement.len() {
                    return Err(IllegalArgument("character to be escaped is missing".into()));
                }
                next_char = replacement[cursor];
                app.push(next_char);
                cursor += 1;
            } else if next_char == '$' as u16 {
                // step over the `$`
                cursor += 1;
                // A trailing '$' has no group after it: error.
                if cursor == replacement.len() {
                    return Err(IllegalArgument(
                        "Illegal group reference: group index is missing".into(),
                    ));
                }
                next_char = replacement[cursor];
                let mut ref_num: i32;
                if next_char == '{' as u16 {
                    cursor += 1;
                    let begin = cursor;
                    while cursor < replacement.len() {
                        next_char = replacement[cursor];
                        if next_char < 0x80 && (next_char as u8).is_ascii_alphanumeric() {
                            cursor += 1;
                        } else {
                            break;
                        }
                    }
                    if begin == cursor {
                        return Err(IllegalArgument(
                            "named capturing group has 0 length name".into(),
                        ));
                    }
                    if next_char != '}' as u16 {
                        return Err(IllegalArgument(
                            "named capturing group is missing trailing '}'".into(),
                        ));
                    }
                    let gname = String::from_utf16_lossy(&replacement[begin..cursor]);
                    if is_digit(replacement[begin]) {
                        return Err(IllegalArgument(format!(
                            "capturing group name {{{gname}}} starts with digit character"
                        )));
                    }
                    let Some(&number) = self.named_groups().get(&gname) else {
                        return Err(IllegalArgument(format!("No group with name {{{gname}}}")));
                    };
                    ref_num = number as i32;
                    cursor += 1;
                } else {
                    // One digit is taken unconditionally.
                    ref_num = i32::from(next_char) - i32::from(b'0');
                    if !(0..=9).contains(&ref_num) {
                        return Err(IllegalArgument("Illegal group reference".into()));
                    }
                    cursor += 1;
                    // Take more digits while the number stays a valid group index.
                    while cursor < replacement.len() {
                        let next_digit = i32::from(replacement[cursor]) - i32::from(b'0');
                        if !(0..=9).contains(&next_digit) {
                            // no further digit
                            break;
                        }
                        let new_ref_num = ref_num * 10 + next_digit;
                        if (self.group_count() as i32) < new_ref_num {
                            break;
                        }
                        ref_num = new_ref_num;
                        cursor += 1;
                    }
                }
                // copy the group's text
                let (s, e) = (self.start_of(ref_num)?, self.end_of(ref_num)?);
                if s != -1 && e != -1 {
                    append_range(app, &self.text, s, e)?;
                }
            } else {
                app.push(next_char);
                cursor += 1;
            }
        }
        Ok(())
    }

    /// `appendTail(sb)`.
    // Java (JDK): java/util/regex/Matcher.java Matcher.appendTail
    pub(crate) fn append_tail(&self, sb: &mut Vec<u16>) -> Result<(), MatcherError> {
        append_range(
            sb,
            &self.text,
            self.last_append_position,
            self.get_text_length(),
        )
    }

    /// `replaceAll(replacement)`.
    // Java (JDK): java/util/regex/Matcher.java Matcher.replaceAll(String)
    pub(crate) fn replace_all(&mut self, replacement: &[u16]) -> Result<Vec<u16>, MatcherError> {
        self.replace_all_with(|_| replacement.to_vec())
    }

    /// `replaceAll(replacer)`.
    // Java (JDK): java/util/regex/Matcher.java Matcher.replaceAll(Function)
    pub(crate) fn replace_all_with(
        &mut self,
        mut replacer: impl FnMut(&Matcher<'p>) -> Vec<u16>,
    ) -> Result<Vec<u16>, MatcherError> {
        self.reset();
        let mut result = self.find();
        if result {
            let mut sb = Vec::new();
            loop {
                let replacement = replacer(self);
                self.append_replacement(&mut sb, &replacement)?;
                result = self.find();
                if !result {
                    break;
                }
            }
            self.append_tail(&mut sb)?;
            return Ok(sb);
        }
        Ok(self.text.clone())
    }

    /// `replaceFirst(replacement)`.
    // Java (JDK): java/util/regex/Matcher.java Matcher.replaceFirst(String)
    pub(crate) fn replace_first(&mut self, replacement: &[u16]) -> Result<Vec<u16>, MatcherError> {
        self.replace_first_with(|_| replacement.to_vec())
    }

    /// `replaceFirst(replacer)`.
    // Java (JDK): java/util/regex/Matcher.java Matcher.replaceFirst(Function)
    pub(crate) fn replace_first_with(
        &mut self,
        replacer: impl FnOnce(&Matcher<'p>) -> Vec<u16>,
    ) -> Result<Vec<u16>, MatcherError> {
        self.reset();
        if !self.find() {
            return Ok(self.text.clone());
        }
        let mut sb = Vec::new();
        let replacement = replacer(self);
        self.append_replacement(&mut sb, &replacement)?;
        self.append_tail(&mut sb)?;
        Ok(sb)
    }

    /// `results()`: the match results of the following `find()` calls, found lazily.
    // Java (JDK): java/util/regex/Matcher.java Matcher.results
    pub(crate) fn results(&mut self) -> Results<'_, 'p> {
        Results {
            matcher: self,
            state: -1,
        }
    }

    /// `regionStart()`.
    pub(crate) fn region_start(&self) -> i32 {
        self.from
    }

    /// `regionEnd()`.
    pub(crate) fn region_end(&self) -> i32 {
        self.to
    }

    /// `hasTransparentBounds()`.
    pub(crate) fn has_transparent_bounds(&self) -> bool {
        self.transparent_bounds
    }

    /// `useTransparentBounds(b)`.
    pub(crate) fn use_transparent_bounds(&mut self, b: bool) {
        self.transparent_bounds = b;
    }

    /// `hasAnchoringBounds()`.
    pub(crate) fn has_anchoring_bounds(&self) -> bool {
        self.anchoring_bounds
    }

    /// `useAnchoringBounds(b)`.
    pub(crate) fn use_anchoring_bounds(&mut self, b: bool) {
        self.anchoring_bounds = b;
    }

    /// `hitEnd()`.
    pub(crate) fn hit_end(&self) -> bool {
        self.hit_end
    }

    /// `requireEnd()`.
    pub(crate) fn require_end(&self) -> bool {
        self.require_end
    }

    /// `toString()`.
    // Java (JDK): java/util/regex/Matcher.java Matcher.toString
    pub(crate) fn to_java_string(&self) -> String {
        let mut sb = format!(
            "java.util.regex.Matcher[pattern={} region={},{} lastmatch=",
            self.pattern.pattern(),
            self.region_start(),
            self.region_end()
        );
        if self.first >= 0 {
            if let Ok(Some(g)) = self.group(0) {
                sb.push_str(&String::from_utf16_lossy(&g));
            }
        }
        sb.push(']');
        sb
    }
}

/// The iterator of [`Matcher::results`] (`MatchResultIterator`).
pub(crate) struct Results<'m, 'p> {
    matcher: &'m mut Matcher<'p>,
    /// Below 0: `find` not tried yet; 0: no further match; 1: a match is pending.
    state: i32,
}

impl Iterator for Results<'_, '_> {
    type Item = MatchResult;

    // Java (JDK): java/util/regex/Matcher.java Matcher.results.MatchResultIterator.next
    fn next(&mut self) -> Option<MatchResult> {
        if self.state < 0 {
            let found = self.matcher.find();
            self.state = if found { 1 } else { 0 };
        }
        if self.state == 0 {
            return None;
        }
        self.state = -1;
        Some(self.matcher.to_match_result())
    }
}
