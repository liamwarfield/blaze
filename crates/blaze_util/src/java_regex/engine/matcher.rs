//! `java.util.regex.Matcher` (JDK 25.0.2): the matcher state and the `match` method of each node
//! class of `Pattern`. The text is held as UTF-16 code units, as Java's `CharSequence` is; every
//! index is a UTF-16 index.
// Java (JDK): java/util/regex/Matcher.java Matcher

use std::collections::HashSet;

use super::super::java_char as ch;
use super::Pattern;
use super::ascii;
use super::grapheme;
use super::nodes::{
    BOUND_LEFT, BOUND_NONE, BOUND_RIGHT, Kind, NodeId, Qtype, SliceKind, char_count,
};
use super::predicates;

/// `Matcher.ENDANCHOR`.
pub(crate) const ENDANCHOR: i32 = 1;
/// `Matcher.NOANCHOR`.
pub(crate) const NOANCHOR: i32 = 0;

/// A `Matcher` of a [`Pattern`] over a text.
pub(crate) struct Matcher<'p> {
    pub(crate) pattern: &'p Pattern,
    pub(crate) text: Vec<u16>,
    pub(crate) groups: Vec<i32>,
    pub(crate) from: i32,
    pub(crate) to: i32,
    pub(crate) lookbehind_to: i32,
    pub(crate) accept_mode: i32,
    pub(crate) first: i32,
    pub(crate) last: i32,
    pub(crate) old_last: i32,
    pub(crate) last_append_position: i32,
    pub(crate) locals: Vec<i32>,
    /// `localsPos` (`IntHashSet[]`).
    pub(crate) locals_pos: Vec<Option<HashSet<i32>>>,
    pub(crate) hit_end: bool,
    pub(crate) require_end: bool,
    pub(crate) transparent_bounds: bool,
    pub(crate) anchoring_bounds: bool,
}

/// `String.charAt` out of range: Java's `StringIndexOutOfBoundsException`.
#[cold]
fn index_out_of_bounds(i: i32, len: usize) -> ! {
    panic!("java.lang.StringIndexOutOfBoundsException: Index {i} out of bounds for length {len}")
}

impl<'p> Matcher<'p> {
    /// `pattern.matcher(text)`.
    // Java (JDK): java/util/regex/Matcher.java Matcher.<init>
    pub(crate) fn new(pattern: &'p Pattern, text: Vec<u16>) -> Matcher<'p> {
        let mut m = Matcher {
            pattern,
            text,
            groups: vec![-1; pattern.capturing_group_count * 2],
            from: 0,
            to: 0,
            lookbehind_to: 0,
            accept_mode: NOANCHOR,
            first: -1,
            last: 0,
            old_last: -1,
            last_append_position: 0,
            locals: vec![-1; pattern.local_count],
            locals_pos: vec![None; pattern.local_tcn_count],
            hit_end: false,
            require_end: false,
            transparent_bounds: false,
            anchoring_bounds: true,
        };
        m.reset();
        m
    }

    /// `reset()`.
    // Java (JDK): java/util/regex/Matcher.java Matcher.reset
    pub(crate) fn reset(&mut self) {
        self.first = -1;
        self.last = 0;
        self.old_last = -1;
        self.groups.fill(-1);
        self.locals.fill(-1);
        for set in self.locals_pos.iter_mut().flatten() {
            set.clear();
        }
        self.last_append_position = 0;
        self.from = 0;
        self.to = self.get_text_length();
    }

    /// `getTextLength()`.
    pub(crate) fn get_text_length(&self) -> i32 {
        self.text.len() as i32
    }

    /// `seq.charAt(i)`.
    #[inline]
    fn char_at(&self, i: i32) -> i32 {
        match usize::try_from(i).ok().and_then(|i| self.text.get(i)) {
            Some(&c) => i32::from(c),
            None => index_out_of_bounds(i, self.text.len()),
        }
    }

    /// `Character.codePointAt(seq, i)`.
    fn code_point_at(&self, i: i32) -> i32 {
        let c1 = self.char_at(i);
        if is_high_surrogate(c1) && i + 1 < self.text.len() as i32 {
            let c2 = i32::from(self.text[(i + 1) as usize]);
            if is_low_surrogate(c2) {
                return to_code_point(c1, c2);
            }
        }
        c1
    }

    /// `Character.codePointBefore(seq, i)`.
    fn code_point_before(&self, i: i32) -> i32 {
        let c2 = self.char_at(i - 1);
        if is_low_surrogate(c2) && i - 1 > 0 {
            let c1 = i32::from(self.text[(i - 2) as usize]);
            if is_high_surrogate(c1) {
                return to_code_point(c1, c2);
            }
        }
        c2
    }

    /// `Pattern.countChars(seq, index, lengthInCodePoints)`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.countChars
    pub(crate) fn count_chars(&self, index: i32, length_in_code_points: i32) -> i32 {
        let length = self.text.len() as i32;
        if length_in_code_points == 1
            && index >= 0
            && index < length
            && !is_high_surrogate(self.char_at(index))
        {
            return 1;
        }
        let mut x = index;
        if length_in_code_points >= 0 {
            let mut i = 0;
            while x < length && i < length_in_code_points {
                let c = self.char_at(x);
                x += 1;
                if is_high_surrogate(c) && x < length && is_low_surrogate(self.char_at(x)) {
                    x += 1;
                }
                i += 1;
            }
            return x - index;
        }
        if index == 0 {
            return 0;
        }
        let len = -length_in_code_points;
        let mut i = 0;
        while x > 0 && i < len {
            x -= 1;
            if is_low_surrogate(self.char_at(x)) && x > 0 && is_high_surrogate(self.char_at(x - 1))
            {
                x -= 1;
            }
            i += 1;
        }
        index - x
    }

    /// `search(from)`.
    // Java (JDK): java/util/regex/Matcher.java Matcher.search
    pub(crate) fn search(&mut self, from: i32) -> bool {
        self.hit_end = false;
        self.require_end = false;
        let from = from.max(0);
        self.first = from;
        self.old_last = if self.old_last < 0 {
            from
        } else {
            self.old_last
        };
        self.groups.fill(-1);
        for set in self.locals_pos.iter_mut().flatten() {
            set.clear();
        }
        self.accept_mode = NOANCHOR;
        let result = self.m(self.pattern.root, from);
        if !result {
            self.first = -1;
        }
        self.old_last = self.last;
        result
    }

    /// `match(from, anchor)`.
    // Java (JDK): java/util/regex/Matcher.java Matcher.match
    pub(crate) fn match_at(&mut self, from: i32, anchor: i32) -> bool {
        self.hit_end = false;
        self.require_end = false;
        let from = from.max(0);
        self.first = from;
        self.old_last = if self.old_last < 0 {
            from
        } else {
            self.old_last
        };
        self.groups.fill(-1);
        for set in self.locals_pos.iter_mut().flatten() {
            set.clear();
        }
        self.accept_mode = anchor;
        let result = self.m(self.pattern.match_root, from);
        if !result {
            self.first = -1;
        }
        self.old_last = self.last;
        result
    }

    /// `matches()`.
    pub(crate) fn matches(&mut self) -> bool {
        self.match_at(self.from, ENDANCHOR)
    }

    /// `lookingAt()`.
    pub(crate) fn looking_at(&mut self) -> bool {
        self.match_at(self.from, NOANCHOR)
    }

    /// `find()`.
    // Java (JDK): java/util/regex/Matcher.java Matcher.find
    pub(crate) fn find(&mut self) -> bool {
        let mut next_search_index = self.last;
        if next_search_index == self.first {
            next_search_index += 1;
        }
        if next_search_index < self.from {
            next_search_index = self.from;
        }
        if next_search_index > self.to {
            self.groups.fill(-1);
            return false;
        }
        self.search(next_search_index)
    }

    /// `find(start)`: panics with Java's `IndexOutOfBoundsException` for a start outside the
    /// text.
    // Java (JDK): java/util/regex/Matcher.java Matcher.find
    pub(crate) fn find_from(&mut self, start: i32) -> bool {
        let limit = self.get_text_length();
        if start < 0 || start > limit {
            panic!("java.lang.IndexOutOfBoundsException: Illegal start index");
        }
        self.reset();
        self.search(start)
    }

    /// `region(start, end)`.
    // Java (JDK): java/util/regex/Matcher.java Matcher.region
    pub(crate) fn region(&mut self, start: i32, end: i32) {
        let len = self.get_text_length();
        if start < 0 || start > len {
            panic!("java.lang.IndexOutOfBoundsException: start");
        }
        if end < 0 || end > len {
            panic!("java.lang.IndexOutOfBoundsException: end");
        }
        if start > end {
            panic!("java.lang.IndexOutOfBoundsException: start > end");
        }
        self.reset();
        self.from = start;
        self.to = end;
    }

    /// `groupCount()`.
    pub(crate) fn group_count(&self) -> usize {
        self.pattern.capturing_group_count - 1
    }

    /// `start(group)` / `end(group)` of a match (`-1` for a group that did not match).
    pub(crate) fn group_span(&self, group: usize) -> (i32, i32) {
        (self.groups[group * 2], self.groups[group * 2 + 1])
    }

    // Java (JDK): java/util/regex/Matcher.java Matcher.checkMatch
    fn check_match(&self) -> Result<(), MatcherError> {
        if self.first < 0 {
            return Err(MatcherError::IllegalState("No match found"));
        }
        Ok(())
    }

    // Java (JDK): java/util/regex/Matcher.java Matcher.checkGroup
    fn check_group(&self, group: i32) -> Result<(), MatcherError> {
        if group < 0 || group > self.group_count() as i32 {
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

    /// `group(group)`: the UTF-16 units of the group's match, `None` for a group that did not
    /// match.
    // Java (JDK): java/util/regex/Matcher.java Matcher.group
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
        Ok(Some(self.text[s as usize..e as usize].to_vec()))
    }

    // ---- Node.match ------------------------------------------------------------------------

    /// `node.match(matcher, i, seq)`.
    pub(crate) fn m(&mut self, id: NodeId, i: i32) -> bool {
        let pattern: &'p Pattern = self.pattern;
        let nodes = &pattern.nodes;
        let next = nodes.nodes[id].next;
        match &nodes.nodes[id].kind {
            // Java (JDK): java/util/regex/Pattern.java Pattern.Node.match
            Kind::Accept => {
                self.last = i;
                self.groups[0] = self.first;
                self.groups[1] = self.last;
                true
            }
            // Java (JDK): java/util/regex/Pattern.java Pattern.LastNode.match
            Kind::LastAccept => {
                if self.accept_mode == ENDANCHOR && i != self.to {
                    return false;
                }
                self.last = i;
                self.groups[0] = self.first;
                self.groups[1] = self.last;
                true
            }
            // Java (JDK): java/util/regex/Pattern.java Pattern.LookBehindEndNode.match
            Kind::LookBehindEnd => i == self.lookbehind_to,
            Kind::Start {
                min_length,
                supplementary,
            } => self.match_start(next, i, *min_length, *supplementary),
            // Java (JDK): java/util/regex/Pattern.java Pattern.Begin.match
            Kind::Begin => {
                let from_index = if self.anchoring_bounds { self.from } else { 0 };
                if i == from_index && self.m(next, i) {
                    self.first = i;
                    self.groups[0] = i;
                    self.groups[1] = self.last;
                    true
                } else {
                    false
                }
            }
            // Java (JDK): java/util/regex/Pattern.java Pattern.End.match
            Kind::End => {
                let end_index = if self.anchoring_bounds {
                    self.to
                } else {
                    self.get_text_length()
                };
                if i == end_index {
                    self.hit_end = true;
                    return self.m(next, i);
                }
                false
            }
            // Java (JDK): java/util/regex/Pattern.java Pattern.Caret.match
            Kind::Caret => {
                let (start_index, end_index) = if self.anchoring_bounds {
                    (self.from, self.to)
                } else {
                    (0, self.get_text_length())
                };
                if i == end_index {
                    self.hit_end = true;
                    return false;
                }
                if i > start_index {
                    let c = self.char_at(i - 1);
                    if c != '\n' as i32 && c != '\r' as i32 && (c | 1) != 0x2029 && c != 0x85 {
                        return false;
                    }
                    if c == '\r' as i32 && self.char_at(i) == '\n' as i32 {
                        return false;
                    }
                }
                self.m(next, i)
            }
            // Java (JDK): java/util/regex/Pattern.java Pattern.UnixCaret.match
            Kind::UnixCaret => {
                let (start_index, end_index) = if self.anchoring_bounds {
                    (self.from, self.to)
                } else {
                    (0, self.get_text_length())
                };
                if i == end_index {
                    self.hit_end = true;
                    return false;
                }
                if i > start_index && self.char_at(i - 1) != '\n' as i32 {
                    return false;
                }
                self.m(next, i)
            }
            // Java (JDK): java/util/regex/Pattern.java Pattern.LastMatch.match
            Kind::LastMatch => {
                if i != self.old_last {
                    return false;
                }
                self.m(next, i)
            }
            Kind::Dollar { multiline } => self.match_dollar(next, i, *multiline),
            // Java (JDK): java/util/regex/Pattern.java Pattern.UnixDollar.match
            Kind::UnixDollar { multiline } => {
                let multiline = *multiline;
                let end_index = if self.anchoring_bounds {
                    self.to
                } else {
                    self.get_text_length()
                };
                if i < end_index {
                    let c = self.char_at(i);
                    if c == '\n' as i32 {
                        if !multiline && i != end_index - 1 {
                            return false;
                        }
                        if multiline {
                            return self.m(next, i);
                        }
                    } else {
                        return false;
                    }
                }
                self.hit_end = true;
                self.require_end = true;
                self.m(next, i)
            }
            // Java (JDK): java/util/regex/Pattern.java Pattern.LineEnding.match
            Kind::LineEnding => {
                let mut i = i;
                if i < self.to {
                    let c = self.char_at(i);
                    if c == 0x0A
                        || c == 0x0B
                        || c == 0x0C
                        || c == 0x85
                        || c == 0x2028
                        || c == 0x2029
                    {
                        return self.m(next, i + 1);
                    }
                    if c == 0x0D {
                        i += 1;
                        if i < self.to {
                            if self.char_at(i) == 0x0A && self.m(next, i + 1) {
                                return true;
                            }
                        } else {
                            self.hit_end = true;
                        }
                        return self.m(next, i);
                    }
                } else {
                    self.hit_end = true;
                }
                false
            }
            Kind::CharProperty { predicate, bmp } => {
                if *bmp {
                    // Java (JDK): java/util/regex/Pattern.java Pattern.BmpCharProperty.match
                    if i < self.to {
                        let c = self.char_at(i);
                        predicate.is(c) && self.m(next, i + 1)
                    } else {
                        self.hit_end = true;
                        false
                    }
                } else {
                    // Java (JDK): java/util/regex/Pattern.java Pattern.CharProperty.match
                    if i < self.to {
                        let c = self.code_point_at(i);
                        let i = i + char_count(c);
                        if i <= self.to {
                            return predicate.is(c) && self.m(next, i);
                        }
                    }
                    self.hit_end = true;
                    false
                }
            }
            Kind::NfcCharProperty { predicate } => {
                let predicate = predicate.clone();
                self.match_nfc_char_property(next, i, &predicate)
            }
            // Java (JDK): java/util/regex/Pattern.java Pattern.XGrapheme.match
            Kind::XGrapheme => {
                if i < self.to {
                    let i = grapheme::next_boundary(&self.text, i, self.to);
                    return self.m(next, i);
                }
                self.hit_end = true;
                false
            }
            // Java (JDK): java/util/regex/Pattern.java Pattern.GraphemeBound.match
            Kind::GraphemeBound => {
                let (start_index, end_index) = if self.transparent_bounds {
                    (0, self.get_text_length())
                } else {
                    (self.from, self.to)
                };
                if i == start_index {
                    // continue with next match
                } else if i < end_index {
                    if is_high_surrogate(self.char_at(i - 1)) && is_low_surrogate(self.char_at(i)) {
                        return false;
                    }
                    if grapheme::next_boundary(&self.text, self.last, end_index) > i {
                        return false;
                    }
                } else {
                    self.hit_end = true;
                    self.require_end = true;
                }
                self.m(next, i)
            }
            Kind::Slice { kind, buffer } => {
                let (kind, buffer) = (*kind, buffer.clone());
                self.match_slice(next, i, kind, &buffer)
            }
            // Java (JDK): java/util/regex/Pattern.java Pattern.Ques.match
            Kind::Ques { atom, qtype } => {
                let (atom, qtype) = (*atom, *qtype);
                match qtype {
                    Qtype::Greedy => {
                        (self.m(atom, i) && {
                            let last = self.last;
                            self.m(next, last)
                        }) || self.m(next, i)
                    }
                    Qtype::Lazy => {
                        self.m(next, i)
                            || (self.m(atom, i) && {
                                let last = self.last;
                                self.m(next, last)
                            })
                    }
                    Qtype::Possessive => {
                        let mut i = i;
                        if self.m(atom, i) {
                            i = self.last;
                        }
                        self.m(next, i)
                    }
                    Qtype::Independent => {
                        self.m(atom, i) && {
                            let last = self.last;
                            self.m(next, last)
                        }
                    }
                }
            }
            Kind::CharPropertyGreedy {
                predicate,
                cmin,
                bmp,
            } => {
                let (predicate, cmin, bmp) = (predicate.clone(), *cmin, *bmp);
                if bmp {
                    self.match_bmp_char_property_greedy(next, i, &predicate, cmin)
                } else {
                    self.match_char_property_greedy(next, i, &predicate, cmin)
                }
            }
            Kind::Curly {
                atom,
                qtype,
                cmin,
                cmax,
            } => {
                let (atom, qtype, cmin, cmax) = (*atom, *qtype, *cmin, *cmax);
                self.match_curly(next, i, atom, qtype, cmin, cmax)
            }
            Kind::GroupCurly {
                atom,
                qtype,
                cmin,
                cmax,
                local_index,
                group_index,
                capture,
            } => {
                let g = GroupCurlyNode {
                    next,
                    atom: *atom,
                    qtype: *qtype,
                    cmin: *cmin,
                    cmax: *cmax,
                    local_index: *local_index,
                    group_index: *group_index,
                    capture: *capture,
                };
                self.match_group_curly(&g, i)
            }
            // Java (JDK): java/util/regex/Pattern.java Pattern.BranchConn.match
            Kind::BranchConn => self.m(next, i),
            // Java (JDK): java/util/regex/Pattern.java Pattern.Branch.match
            Kind::Branch { atoms, conn } => {
                let conn_next = nodes.nodes[*conn].next;
                let atoms = atoms.clone();
                for atom in atoms {
                    match atom {
                        None => {
                            if self.m(conn_next, i) {
                                return true;
                            }
                        }
                        Some(atom) => {
                            if self.m(atom, i) {
                                return true;
                            }
                        }
                    }
                }
                false
            }
            // Java (JDK): java/util/regex/Pattern.java Pattern.GroupHead.match
            Kind::GroupHead { local_index } => {
                let local_index = *local_index;
                let save = self.locals[local_index];
                self.locals[local_index] = i;
                let ret = self.m(next, i);
                self.locals[local_index] = save;
                ret
            }
            // Java (JDK): java/util/regex/Pattern.java Pattern.GroupTail.match
            Kind::GroupTail {
                local_index,
                group_index,
            } => {
                let (local_index, group_index) = (*local_index, *group_index);
                let tmp = self.locals[local_index];
                if tmp >= 0 {
                    // This is the normal group case.
                    let group_start = self.groups[group_index];
                    let group_end = self.groups[group_index + 1];
                    self.groups[group_index] = tmp;
                    self.groups[group_index + 1] = i;
                    if self.m(next, i) {
                        return true;
                    }
                    self.groups[group_index] = group_start;
                    self.groups[group_index + 1] = group_end;
                    false
                } else {
                    // This is a group reference case.
                    self.last = i;
                    true
                }
            }
            // Java (JDK): java/util/regex/Pattern.java Pattern.Prolog.match
            Kind::Prolog { loop_node } => {
                let loop_node = *loop_node;
                self.match_loop_init(loop_node, i)
            }
            Kind::Loop { .. } => self.match_loop(id, i),
            // Java (JDK): java/util/regex/Pattern.java Pattern.BackRef.match
            Kind::BackRef { group_index } => {
                let group_index = *group_index;
                if group_index >= self.groups.len() {
                    return false;
                }
                let j = self.groups[group_index];
                let k = self.groups[group_index + 1];
                let group_size = k - j;
                // If the referenced group didn't match, neither can this
                if j < 0 {
                    return false;
                }
                // If there isn't enough input left no match
                if i + group_size > self.to {
                    self.hit_end = true;
                    return false;
                }
                // Check each new char to make sure it matches what the group referenced
                // matched last time around
                for index in 0..group_size {
                    if self.char_at(i + index) != self.char_at(j + index) {
                        return false;
                    }
                }
                self.m(next, i + group_size)
            }
            Kind::CiBackRef {
                group_index,
                do_unicode_case,
            } => {
                let (group_index, do_unicode_case) = (*group_index, *do_unicode_case);
                self.match_ci_back_ref(next, i, group_index, do_unicode_case)
            }
            // Java (JDK): java/util/regex/Pattern.java Pattern.First.match
            Kind::First { atom } => {
                let atom = *atom;
                if matches!(nodes.nodes[atom].kind, Kind::BnM { .. }) {
                    return self.m(atom, i) && {
                        let last = self.last;
                        self.m(next, last)
                    };
                }
                let mut i = i;
                loop {
                    if i > self.to {
                        self.hit_end = true;
                        return false;
                    }
                    if self.m(atom, i) {
                        let last = self.last;
                        return self.m(next, last);
                    }
                    i += self.count_chars(i, 1);
                    self.first += 1;
                }
            }
            // Java (JDK): java/util/regex/Pattern.java Pattern.Pos.match
            Kind::Pos { cond } => {
                let cond = *cond;
                let saved_to = self.to;
                if self.transparent_bounds {
                    self.to = self.get_text_length();
                }
                let condition_matched = self.m(cond, i);
                self.to = saved_to;
                condition_matched && self.m(next, i)
            }
            // Java (JDK): java/util/regex/Pattern.java Pattern.Neg.match
            Kind::Neg { cond } => {
                let cond = *cond;
                let saved_to = self.to;
                if self.transparent_bounds {
                    self.to = self.get_text_length();
                }
                let condition_matched = if i < self.to {
                    !self.m(cond, i)
                } else {
                    // If a negative lookahead succeeds then more input could cause it to fail!
                    self.require_end = true;
                    !self.m(cond, i)
                };
                self.to = saved_to;
                condition_matched && self.m(next, i)
            }
            Kind::Behind {
                cond,
                rmax,
                rmin,
                supplementary,
                negated,
            } => {
                let (cond, rmax, rmin, supplementary, negated) =
                    (*cond, *rmax, *rmin, *supplementary, *negated);
                self.match_behind(next, i, cond, rmax, rmin, supplementary, negated)
            }
            // Java (JDK): java/util/regex/Pattern.java Pattern.Bound.match
            Kind::Bound { ty, use_uword } => {
                let (ty, use_uword) = (*ty, *use_uword);
                (self.bound_check(i, use_uword) & ty) > 0 && self.m(next, i)
            }
            Kind::BnM {
                buffer,
                last_occ,
                opto_sft,
                supplementary,
                length_in_chars,
            } => {
                let (buffer, last_occ, opto_sft) =
                    (buffer.clone(), last_occ.clone(), opto_sft.clone());
                if *supplementary {
                    let length_in_chars = *length_in_chars;
                    self.match_bnms(next, i, &buffer, &last_occ, &opto_sft, length_in_chars)
                } else {
                    self.match_bnm(next, i, &buffer, &last_occ, &opto_sft)
                }
            }
        }
    }

    /// `Start.match` / `StartS.match`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.Start.match
    // Java (JDK): java/util/regex/Pattern.java Pattern.StartS.match
    fn match_start(&mut self, next: NodeId, i: i32, min_length: i32, supplementary: bool) -> bool {
        let mut i = i;
        if i > self.to - min_length {
            self.hit_end = true;
            return false;
        }
        let guard = self.to - min_length;
        if !supplementary {
            while i <= guard {
                if self.m(next, i) {
                    self.first = i;
                    self.groups[0] = self.first;
                    self.groups[1] = self.last;
                    return true;
                }
                i += 1;
            }
        } else {
            while i <= guard {
                // if ((ret = next.match(matcher, i, seq)) || i == guard)
                if self.m(next, i) {
                    self.first = i;
                    self.groups[0] = self.first;
                    self.groups[1] = self.last;
                    return true;
                }
                if i == guard {
                    break;
                }
                // Optimization to move to the next character. This is faster than
                // countChars(seq, i, 1).
                let c = self.char_at(i);
                i += 1;
                if is_high_surrogate(c)
                    && i < self.text.len() as i32
                    && is_low_surrogate(self.char_at(i))
                {
                    i += 1;
                }
            }
        }
        self.hit_end = true;
        false
    }

    /// `Dollar.match`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.Dollar.match
    fn match_dollar(&mut self, next: NodeId, i: i32, multiline: bool) -> bool {
        let end_index = if self.anchoring_bounds {
            self.to
        } else {
            self.get_text_length()
        };
        if !multiline {
            if i < end_index - 2 {
                return false;
            }
            if i == end_index - 2 {
                let c = self.char_at(i);
                if c != '\r' as i32 {
                    return false;
                }
                let c = self.char_at(i + 1);
                if c != '\n' as i32 {
                    return false;
                }
            }
        }
        // Matches before any line terminator; also matches at the end of input
        // Before line terminator:
        // If multiline, we match here no matter what
        // If not multiline, fall through so that the end
        // is marked as hit; this must be a /r/n or a /n
        // at the very end so the end was hit; more input
        // could make this not match here
        if i < end_index {
            let c = self.char_at(i);
            if c == '\n' as i32 {
                // No match between \r\n
                if i > 0 && self.char_at(i - 1) == '\r' as i32 {
                    return false;
                }
                if multiline {
                    return self.m(next, i);
                }
            } else if c == '\r' as i32 || c == 0x85 || (c | 1) == 0x2029 {
                if multiline {
                    return self.m(next, i);
                }
            } else {
                // No line terminator, no match
                return false;
            }
        }
        // Matched at current end so hit end
        self.hit_end = true;
        // If a $ matches because of end of input, then more input
        // could cause it to fail!
        self.require_end = true;
        self.m(next, i)
    }

    /// `NFCCharProperty.match`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.NFCCharProperty.match
    fn match_nfc_char_property(
        &mut self,
        next: NodeId,
        i: i32,
        predicate: &predicates::CharPredicate,
    ) -> bool {
        if i < self.to {
            let mut ch0 = self.code_point_at(i);
            let n = char_count(ch0);
            let mut j = grapheme::next_boundary(&self.text, i, self.to);
            if i + n == j {
                // single cp grapheme, assume nfc
                if predicate.is(ch0) {
                    return self.m(next, j);
                }
            } else {
                while i + n < j {
                    let nfc = super::normalizer::nfc(&self.text[i as usize..j as usize]);
                    let cps: Vec<i32> = decode_code_points(&nfc);
                    if cps.len() == 1 && predicate.is(cps[0]) && self.m(next, j) {
                        return true;
                    }
                    ch0 = self.code_point_before(j);
                    j -= char_count(ch0);
                }
            }
            if j < self.to {
                return false;
            }
        } else {
            self.hit_end = true;
        }
        false
    }

    /// The `match` of the slice nodes.
    // Java (JDK): java/util/regex/Pattern.java Pattern.Slice.match
    // Java (JDK): java/util/regex/Pattern.java Pattern.SliceI.match
    // Java (JDK): java/util/regex/Pattern.java Pattern.SliceU.match
    // Java (JDK): java/util/regex/Pattern.java Pattern.SliceS.match
    // Java (JDK): java/util/regex/Pattern.java Pattern.SliceIS.match
    fn match_slice(&mut self, next: NodeId, i: i32, kind: SliceKind, buf: &[i32]) -> bool {
        let len = buf.len() as i32;
        match kind {
            SliceKind::Slice | SliceKind::SliceI | SliceKind::SliceU => {
                for j in 0..len {
                    if i + j >= self.to {
                        self.hit_end = true;
                        return false;
                    }
                    let c = self.char_at(i + j);
                    let b = buf[j as usize];
                    let ok = match kind {
                        SliceKind::Slice => b == c,
                        SliceKind::SliceI => b == c || b == ascii::to_lower(c),
                        _ => b == c || b == ch::to_lower_case(ch::to_upper_case(c)),
                    };
                    if !ok {
                        return false;
                    }
                }
                self.m(next, i + len)
            }
            SliceKind::SliceS | SliceKind::SliceIS | SliceKind::SliceUS => {
                let mut x = i;
                for &b in buf {
                    if x >= self.to {
                        self.hit_end = true;
                        return false;
                    }
                    let c = self.code_point_at(x);
                    let ok = match kind {
                        SliceKind::SliceS => b == c,
                        SliceKind::SliceIS => b == c || b == ascii::to_lower(c),
                        _ => b == c || b == ch::to_lower_case(ch::to_upper_case(c)),
                    };
                    if !ok {
                        return false;
                    }
                    x += char_count(c);
                    if x > self.to {
                        self.hit_end = true;
                        return false;
                    }
                }
                self.m(next, x)
            }
        }
    }

    /// `CharPropertyGreedy.match`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.CharPropertyGreedy.match
    fn match_char_property_greedy(
        &mut self,
        next: NodeId,
        i: i32,
        predicate: &predicates::CharPredicate,
        cmin: i32,
    ) -> bool {
        let starti = i;
        let mut i = i;
        let mut n = 0;
        let to = self.to;
        while i < to {
            let mut c = self.code_point_at(i);
            let mut len = char_count(c);
            if i + len > to {
                // the region cut off the high half of a surrogate pair
                self.hit_end = true;
                c = self.char_at(i);
                len = 1;
            }
            if !predicate.is(c) {
                break;
            }
            i += len;
            n += 1;
        }
        if i >= to {
            self.hit_end = true;
        }
        while n >= cmin {
            if self.m(next, i) {
                return true;
            }
            if n == cmin {
                return false;
            }
            // backing off if match fails
            let c = self.code_point_before(i);
            // check if the region cut off the low half of a surrogate pair
            i = starti.max(i - char_count(c));
            n -= 1;
        }
        false
    }

    /// `BmpCharPropertyGreedy.match`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.BmpCharPropertyGreedy.match
    fn match_bmp_char_property_greedy(
        &mut self,
        next: NodeId,
        i: i32,
        predicate: &predicates::CharPredicate,
        cmin: i32,
    ) -> bool {
        let mut i = i;
        let mut n = 0;
        let to = self.to;
        while i < to && predicate.is(self.char_at(i)) {
            i += 1;
            n += 1;
        }
        if i >= to {
            self.hit_end = true;
        }
        while n >= cmin {
            if self.m(next, i) {
                return true;
            }
            i -= 1; // backing off if match fails
            n -= 1;
        }
        false
    }

    /// `Curly.match` with `match0` (greedy), `match1` (lazy), `match2` (possessive).
    // Java (JDK): java/util/regex/Pattern.java Pattern.Curly.match
    fn match_curly(
        &mut self,
        next: NodeId,
        i: i32,
        atom: NodeId,
        qtype: Qtype,
        cmin: i32,
        cmax: i32,
    ) -> bool {
        let mut i = i;
        let mut j = 0;
        while j < cmin {
            if self.m(atom, i) {
                i = self.last;
                j += 1;
                continue;
            }
            return false;
        }
        match qtype {
            Qtype::Greedy => self.curly_match0(next, i, j, atom, cmax),
            Qtype::Lazy => self.curly_match1(next, i, j, atom, cmax),
            _ => self.curly_match2(next, i, j, atom, cmax),
        }
    }

    /// `Curly.match0`: greedy.
    // Java (JDK): java/util/regex/Pattern.java Pattern.Curly.match0
    fn curly_match0(&mut self, next: NodeId, i: i32, j: i32, atom: NodeId, cmax: i32) -> bool {
        let (mut i, mut j) = (i, j);
        if j >= cmax {
            // We have matched the maximum... continue with the rest of the regular expression
            return self.m(next, i);
        }
        let back_limit = j;
        if self.m(atom, i) {
            // k is the length of this match
            let k = self.last - i;
            if k != 0 {
                // Move up index and number matched
                i = self.last;
                j += 1;
                // We are greedy so match as many as we can
                while j < cmax {
                    if !self.m(atom, i) {
                        break;
                    }
                    if i + k != self.last {
                        let last = self.last;
                        if self.curly_match0(next, last, j + 1, atom, cmax) {
                            return true;
                        }
                        break;
                    }
                    i += k;
                    j += 1;
                }
                // Handle backing off if match fails
                while j >= back_limit {
                    if self.m(next, i) {
                        return true;
                    }
                    i -= k;
                    j -= 1;
                }
                return false;
            }
            // Zero length match: fall out to next.match
        }
        self.m(next, i)
    }

    /// `Curly.match1`: reluctant.
    // Java (JDK): java/util/regex/Pattern.java Pattern.Curly.match1
    fn curly_match1(&mut self, next: NodeId, i: i32, j: i32, atom: NodeId, cmax: i32) -> bool {
        let (mut i, mut j) = (i, j);
        loop {
            // Try finishing match without consuming any more
            if self.m(next, i) {
                return true;
            }
            // At the maximum, no match found
            if j >= cmax {
                return false;
            }
            // Okay, must try one more atom
            if !self.m(atom, i) {
                return false;
            }
            // If we haven't moved forward then must break out
            if i == self.last {
                return false;
            }
            // Move up index and number matched
            i = self.last;
            j += 1;
        }
    }

    /// `Curly.match2`: possessive.
    // Java (JDK): java/util/regex/Pattern.java Pattern.Curly.match2
    fn curly_match2(&mut self, next: NodeId, i: i32, j: i32, atom: NodeId, cmax: i32) -> bool {
        let (mut i, mut j) = (i, j);
        while j < cmax {
            if !self.m(atom, i) {
                break;
            }
            if i == self.last {
                break;
            }
            i = self.last;
            j += 1;
        }
        self.m(next, i)
    }

    /// `GroupCurly.match`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.GroupCurly.match
    fn match_group_curly(&mut self, g: &GroupCurlyNode, i: i32) -> bool {
        let mut i = i;
        let save0 = self.locals[g.local_index];
        let (mut save1, mut save2) = (0, 0);
        if g.capture {
            save1 = self.groups[g.group_index];
            save2 = self.groups[g.group_index + 1];
        }
        // Notify GroupTail there is no need to setup group info because it will be set here
        self.locals[g.local_index] = -1;
        let mut ret = true;
        for _ in 0..g.cmin {
            if self.m(g.atom, i) {
                if g.capture {
                    self.groups[g.group_index] = i;
                    self.groups[g.group_index + 1] = self.last;
                }
                i = self.last;
            } else {
                ret = false;
                break;
            }
        }
        if ret {
            ret = match g.qtype {
                Qtype::Greedy => self.group_curly_match0(g, i, g.cmin),
                Qtype::Lazy => self.group_curly_match1(g, i, g.cmin),
                _ => self.group_curly_match2(g, i, g.cmin),
            };
        }
        if !ret {
            self.locals[g.local_index] = save0;
            if g.capture {
                self.groups[g.group_index] = save1;
                self.groups[g.group_index + 1] = save2;
            }
        }
        ret
    }

    /// `GroupCurly.match0`: aggressive group match.
    // Java (JDK): java/util/regex/Pattern.java Pattern.GroupCurly.match0
    fn group_curly_match0(&mut self, g: &GroupCurlyNode, i: i32, j: i32) -> bool {
        let (mut i, mut j) = (i, j);
        // don't back off passing the starting "j"
        let min = j;
        let (mut save0, mut save1) = (0, 0);
        if g.capture {
            save0 = self.groups[g.group_index];
            save1 = self.groups[g.group_index + 1];
        }
        'outer: {
            if j >= g.cmax {
                break 'outer;
            }
            if !self.m(g.atom, i) {
                break 'outer;
            }
            let k = self.last - i;
            if k <= 0 {
                if g.capture {
                    self.groups[g.group_index] = i;
                    self.groups[g.group_index + 1] = i + k;
                }
                i += k;
                break 'outer;
            }
            loop {
                if g.capture {
                    self.groups[g.group_index] = i;
                    self.groups[g.group_index + 1] = i + k;
                }
                i += k;
                j += 1;
                if j >= g.cmax {
                    break;
                }
                if !self.m(g.atom, i) {
                    break;
                }
                if i + k != self.last {
                    if self.group_curly_match0(g, i, j) {
                        return true;
                    }
                    break;
                }
            }
            while j > min {
                if self.m(g.next, i) {
                    if g.capture {
                        self.groups[g.group_index + 1] = i;
                        self.groups[g.group_index] = i - k;
                    }
                    return true;
                }
                // backing off
                i -= k;
                if g.capture {
                    self.groups[g.group_index + 1] = i;
                    self.groups[g.group_index] = i - k;
                }
                j -= 1;
            }
        }
        // Restore the group indices: the loop above may have changed them.
        if g.capture {
            self.groups[g.group_index] = save0;
            self.groups[g.group_index + 1] = save1;
        }
        self.m(g.next, i)
    }

    /// `GroupCurly.match1`: reluctant matching.
    // Java (JDK): java/util/regex/Pattern.java Pattern.GroupCurly.match1
    fn group_curly_match1(&mut self, g: &GroupCurlyNode, i: i32, j: i32) -> bool {
        let (mut i, mut j) = (i, j);
        loop {
            if self.m(g.next, i) {
                return true;
            }
            if j >= g.cmax {
                return false;
            }
            if !self.m(g.atom, i) {
                return false;
            }
            if i == self.last {
                return false;
            }
            if g.capture {
                self.groups[g.group_index] = i;
                self.groups[g.group_index + 1] = self.last;
            }
            i = self.last;
            j += 1;
        }
    }

    /// `GroupCurly.match2`: possessive matching.
    // Java (JDK): java/util/regex/Pattern.java Pattern.GroupCurly.match2
    fn group_curly_match2(&mut self, g: &GroupCurlyNode, i: i32, j: i32) -> bool {
        let (mut i, mut j) = (i, j);
        while j < g.cmax {
            if !self.m(g.atom, i) {
                break;
            }
            if g.capture {
                self.groups[g.group_index] = i;
                self.groups[g.group_index + 1] = self.last;
            }
            if i == self.last {
                break;
            }
            i = self.last;
            j += 1;
        }
        self.m(g.next, i)
    }

    /// `Loop.match` / `LazyLoop.match`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.Loop.match
    // Java (JDK): java/util/regex/Pattern.java Pattern.LazyLoop.match
    fn match_loop(&mut self, id: NodeId, i: i32) -> bool {
        let pattern: &'p Pattern = self.pattern;
        let nodes = &pattern.nodes;
        let next = nodes.nodes[id].next;
        let Kind::Loop {
            body,
            count_index,
            begin_index,
            cmin,
            cmax,
            pos_index,
            lazy,
        } = nodes.nodes[id].kind
        else {
            unreachable!("a Loop node");
        };
        // Avoid infinite loop in zero-length case.
        if i > self.locals[begin_index] {
            let count = self.locals[count_index];
            // This block is for before we reach the minimum iterations required for the loop
            // to match
            if count < cmin {
                self.locals[count_index] = count + 1;
                let b = self.m(body, i);
                // If match failed we must backtrack, so the loop count should NOT be
                // incremented
                if !b {
                    self.locals[count_index] = count;
                }
                // Return success or failure since we are under minimum
                return b;
            }
            if lazy {
                if self.m(next, i) {
                    return true;
                }
                if count < cmax {
                    self.locals[count_index] = count + 1;
                    let result = self.m(body, i);
                    // If match failed we must backtrack, so the loop count should NOT be
                    // incremented
                    if !result {
                        self.locals[count_index] = count;
                    }
                    return result;
                }
                return false;
            }
            // This block is for after we have the minimum iterations required for the loop
            // to match
            if count < cmax {
                // Let's check if we have already tried and failed at this starting position
                // "i" in the past. If yes, then just return false without trying again, to
                // stop the exponential backtracking.
                if pos_index != -1
                    && self.locals_pos[pos_index as usize]
                        .as_ref()
                        .is_some_and(|s| s.contains(&i))
                {
                    return self.m(next, i);
                }
                self.locals[count_index] = count + 1;
                if self.m(body, i) {
                    return true;
                }
                // If match failed we must backtrack, so the loop count should NOT be
                // incremented
                self.locals[count_index] = count;
                // save the failed position
                if pos_index != -1 {
                    self.locals_pos[pos_index as usize]
                        .get_or_insert_with(HashSet::new)
                        .insert(i);
                }
            }
        }
        self.m(next, i)
    }

    /// `Loop.matchInit` / `LazyLoop.matchInit`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.Loop.matchInit
    // Java (JDK): java/util/regex/Pattern.java Pattern.LazyLoop.matchInit
    fn match_loop_init(&mut self, id: NodeId, i: i32) -> bool {
        let pattern: &'p Pattern = self.pattern;
        let nodes = &pattern.nodes;
        let next = nodes.nodes[id].next;
        let Kind::Loop {
            body,
            count_index,
            cmin,
            cmax,
            pos_index,
            lazy,
            ..
        } = nodes.nodes[id].kind
        else {
            unreachable!("a Loop node");
        };
        let save = self.locals[count_index];
        let ret;
        if lazy {
            if 0 < cmin {
                self.locals[count_index] = 1;
                ret = self.m(body, i);
            } else if self.m(next, i) {
                ret = true;
            } else if 0 < cmax {
                self.locals[count_index] = 1;
                ret = self.m(body, i);
            } else {
                ret = false;
            }
        } else {
            if pos_index != -1 && self.locals_pos[pos_index as usize].is_none() {
                self.locals_pos[pos_index as usize] = Some(HashSet::new());
            }
            if 0 < cmin {
                self.locals[count_index] = 1;
                ret = self.m(body, i);
            } else if 0 < cmax {
                self.locals[count_index] = 1;
                let r = self.m(body, i);
                ret = if !r { self.m(next, i) } else { r };
            } else {
                ret = self.m(next, i);
            }
        }
        self.locals[count_index] = save;
        ret
    }

    /// `CIBackRef.match`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.CIBackRef.match
    fn match_ci_back_ref(
        &mut self,
        next: NodeId,
        i: i32,
        group_index: usize,
        do_unicode_case: bool,
    ) -> bool {
        if group_index >= self.groups.len() {
            return false;
        }
        let mut j = self.groups[group_index];
        let k = self.groups[group_index + 1];
        let group_size_chars = k - j; // Group size in chars
        // If the referenced group didn't match, neither can this
        if j < 0 {
            return false;
        }
        // If there isn't enough input left no match
        if i + group_size_chars > self.to {
            self.hit_end = true;
            return false;
        }
        // Check each new char to make sure it matches what the group referenced matched last
        // time around
        let mut x = i;
        let mut group_codepoints = group_size_chars;
        let mut index = 0;
        while index < group_codepoints {
            let c1 = self.code_point_at(x);
            let c2 = self.code_point_at(j);
            if c1 != c2 {
                if do_unicode_case {
                    let cc1 = ch::to_upper_case(c1);
                    let cc2 = ch::to_upper_case(c2);
                    if cc1 != cc2 && ch::to_lower_case(cc1) != ch::to_lower_case(cc2) {
                        return false;
                    }
                } else if ascii::to_lower(c1) != ascii::to_lower(c2) {
                    return false;
                }
            }
            x += char_count(c1);
            j += char_count(c2);
            if c1 >= ch::MIN_SUPPLEMENTARY_CODE_POINT {
                group_codepoints -= 1;
            }
            index += 1;
        }
        self.m(next, i + group_size_chars)
    }

    /// `Behind.match` / `BehindS.match` / `NotBehind.match` / `NotBehindS.match`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.Behind.match
    // Java (JDK): java/util/regex/Pattern.java Pattern.BehindS.match
    // Java (JDK): java/util/regex/Pattern.java Pattern.NotBehind.match
    // Java (JDK): java/util/regex/Pattern.java Pattern.NotBehindS.match
    #[allow(clippy::too_many_arguments)]
    fn match_behind(
        &mut self,
        next: NodeId,
        i: i32,
        cond: NodeId,
        rmax: i32,
        rmin: i32,
        supplementary: bool,
        negated: bool,
    ) -> bool {
        let (rmax_chars, rmin_chars) = if supplementary {
            (self.count_chars(i, -rmax), self.count_chars(i, -rmin))
        } else {
            (rmax, rmin)
        };
        let saved_from = self.from;
        let saved_lbt = self.lookbehind_to;
        let mut condition_matched = false;
        let start_index = if !self.transparent_bounds {
            self.from
        } else {
            0
        };
        let from = (i.wrapping_sub(rmax_chars)).max(start_index);
        // Set end boundary
        self.lookbehind_to = i;
        // Relax transparent region boundaries for lookbehind
        if self.transparent_bounds {
            self.from = 0;
        }
        let mut j = i - rmin_chars;
        while !condition_matched && j >= from {
            condition_matched = self.m(cond, j);
            if supplementary {
                j -= if j > from { self.count_chars(j, -1) } else { 1 };
            } else {
                j -= 1;
            }
        }
        self.from = saved_from;
        self.lookbehind_to = saved_lbt;
        if negated {
            !condition_matched && self.m(next, i)
        } else {
            condition_matched && self.m(next, i)
        }
    }

    /// `Bound.check`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.Bound.check
    fn bound_check(&mut self, i: i32, use_uword: bool) -> i32 {
        let is_word = |c: i32| {
            if use_uword {
                predicates::word().is(c)
            } else {
                predicates::ascii_word().is(c)
            }
        };
        let mut left = false;
        let (start_index, end_index) = if self.transparent_bounds {
            (0, self.get_text_length())
        } else {
            (self.from, self.to)
        };
        if i > start_index {
            let c = self.code_point_before(i);
            left = is_word(c)
                || (ch::get_type(c) == ch::NON_SPACING_MARK && self.has_base_character(i - 1));
        }
        let mut right = false;
        if i < end_index {
            let c = self.code_point_at(i);
            right = is_word(c)
                || (ch::get_type(c) == ch::NON_SPACING_MARK && self.has_base_character(i));
        } else {
            // Tried to access char past the end
            self.hit_end = true;
            // The addition of another char could wreck a boundary
            self.require_end = true;
        }
        if left ^ right {
            if right { BOUND_LEFT } else { BOUND_RIGHT }
        } else {
            BOUND_NONE
        }
    }

    /// `Pattern.hasBaseCharacter`: non-spacing marks only count as word characters in
    /// boundaries if they have a base character.
    // Java (JDK): java/util/regex/Pattern.java Pattern.hasBaseCharacter
    fn has_base_character(&self, i: i32) -> bool {
        let start = if !self.transparent_bounds {
            self.from
        } else {
            0
        };
        let mut x = i;
        while x >= start {
            let c = self.code_point_at(x);
            if ch::is_letter_or_digit(c) {
                return true;
            }
            if ch::get_type(c) == ch::NON_SPACING_MARK {
                x -= 1;
                continue;
            }
            return false;
        }
        false
    }

    /// `BnM.match`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.BnM.match
    fn match_bnm(
        &mut self,
        next: NodeId,
        i: i32,
        src: &[i32],
        last_occ: &[i32],
        opto_sft: &[i32],
    ) -> bool {
        let mut i = i;
        let pattern_length = src.len() as i32;
        let last = self.to - pattern_length;
        // Loop over all possible match positions in text
        'next: while i <= last {
            // Loop over pattern from right to left
            let mut j = pattern_length - 1;
            while j >= 0 {
                let c = self.char_at(i + j);
                if c != src[j as usize] {
                    // Shift search to the right by the maximum of the bad character shift and
                    // the good suffix shift
                    i += (j + 1 - last_occ[(c & 0x7F) as usize]).max(opto_sft[j as usize]);
                    continue 'next;
                }
                j -= 1;
            }
            // Entire pattern matched starting at i
            self.first = i;
            let ret = self.m(next, i + pattern_length);
            if ret {
                self.first = i;
                self.groups[0] = self.first;
                self.groups[1] = self.last;
                return true;
            }
            i += 1;
        }
        // BnM is only used as the leading node in the unanchored case, and it replaced its
        // Start() which always searches to the end if it doesn't find what it's looking for,
        // so hitEnd is true.
        self.hit_end = true;
        false
    }

    /// `BnMS.match`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.BnMS.match
    fn match_bnms(
        &mut self,
        next: NodeId,
        i: i32,
        src: &[i32],
        last_occ: &[i32],
        opto_sft: &[i32],
        length_in_chars: i32,
    ) -> bool {
        let mut i = i;
        let pattern_length = src.len() as i32;
        let last = self.to - length_in_chars;
        // Loop over all possible match positions in text
        'next: while i <= last {
            // Loop over pattern from right to left
            let mut j = self.count_chars(i, pattern_length);
            let mut x = pattern_length - 1;
            while j > 0 {
                let c = self.code_point_before(i + j);
                if c != src[x as usize] {
                    // Shift search to the right by the maximum of the bad character shift and
                    // the good suffix shift
                    let n = (x + 1 - last_occ[(c & 0x7F) as usize]).max(opto_sft[x as usize]);
                    i += self.count_chars(i, n);
                    continue 'next;
                }
                j -= char_count(c);
                x -= 1;
            }
            // Entire pattern matched starting at i
            self.first = i;
            let ret = self.m(next, i + length_in_chars);
            if ret {
                self.first = i;
                self.groups[0] = self.first;
                self.groups[1] = self.last;
                return true;
            }
            i += self.count_chars(i, 1);
        }
        self.hit_end = true;
        false
    }
}

/// The exceptions `Matcher`'s accessors throw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MatcherError {
    /// `IllegalStateException` (no match).
    IllegalState(&'static str),
    /// `IndexOutOfBoundsException` (no such group).
    IndexOutOfBounds(String),
    /// `IllegalArgumentException` (a bad replacement string or group name).
    IllegalArgument(String),
}

/// The fields of a `GroupCurly` node and its `next`.
struct GroupCurlyNode {
    next: NodeId,
    atom: NodeId,
    qtype: Qtype,
    cmin: i32,
    cmax: i32,
    local_index: usize,
    group_index: usize,
    capture: bool,
}

pub(crate) fn is_high_surrogate(c: i32) -> bool {
    (ch::MIN_HIGH_SURROGATE..=ch::MAX_HIGH_SURROGATE).contains(&c)
}

pub(crate) fn is_low_surrogate(c: i32) -> bool {
    (ch::MIN_LOW_SURROGATE..=ch::MAX_LOW_SURROGATE).contains(&c)
}

/// `Character.toCodePoint(high, low)`.
pub(crate) fn to_code_point(high: i32, low: i32) -> i32 {
    ((high << 10) + low) + (0x10000 - (0xD800 << 10) - 0xDC00)
}

/// The code points of UTF-16 `units` (`String.codePoints()`; an unpaired surrogate is its own
/// code point).
pub(crate) fn decode_code_points(units: &[u16]) -> Vec<i32> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < units.len() {
        let c = i32::from(units[i]);
        if is_high_surrogate(c) && i + 1 < units.len() && is_low_surrogate(i32::from(units[i + 1]))
        {
            out.push(to_code_point(c, i32::from(units[i + 1])));
            i += 2;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}
