//! The compiler of `java.util.regex.Pattern` (JDK 25.0.2): `compile`, `RemoveQEQuoting`,
//! `expr`, `sequence`, `atom`, `escape`, `clazz`, `range`, `family`, `group0`, `closure` and
//! their helpers, building the node graph of [`super::nodes`].
// Java (JDK): java/util/regex/Pattern.java Pattern.compile

use std::collections::HashMap;

use super::super::PatternSyntaxException;
use super::super::java_char as ch;
use super::ascii;
use super::nodes::{
    ACCEPT, BOUND_BOTH, BOUND_NONE, Kind, LAST_ACCEPT, LOOK_BEHIND_END, MAX_REPS, NodeId, Nodes,
    Qtype, SliceKind, TreeInfo,
};
use super::predicates::{self as p, BitClass, CharPredicate};
use super::{
    CANON_EQ, CASE_INSENSITIVE, COMMENTS, DOTALL, LITERAL, MULTILINE, UNICODE_CASE,
    UNICODE_CHARACTER_CLASS, UNIX_LINES,
};

type R<T> = Result<T, PatternSyntaxException>;

/// What `compile` leaves on the `Pattern`.
pub(crate) struct Compiled {
    pub(crate) nodes: Nodes,
    pub(crate) root: NodeId,
    pub(crate) match_root: NodeId,
    pub(crate) capturing_group_count: usize,
    pub(crate) local_count: usize,
    pub(crate) local_tcn_count: usize,
    pub(crate) named_groups: HashMap<String, usize>,
    /// The field `flags`: the flags given (with `UNICODE_CASE` added for
    /// `UNICODE_CHARACTER_CLASS`).
    pub(crate) flags: i32,
    /// `flags0` after compiling, which `flags()` returns: `flags` with the inline flags of the
    /// top level applied.
    pub(crate) flags0: i32,
}

/// The compiler state (`Pattern`'s transient fields).
struct Parser {
    flags0: i32,
    normalized_pattern: String,
    /// `temp`: the pattern's code points, followed by two zeros.
    temp: Vec<i32>,
    cursor: usize,
    pattern_length: usize,
    buffer: Vec<i32>,
    named_groups: HashMap<String, usize>,
    top_closure_nodes: Vec<NodeId>,
    has_supplementary: bool,
    has_group_ref: bool,
    capturing_group_count: usize,
    local_count: usize,
    local_tcn_count: usize,
    /// `root`: the "double return" of `sequence`, `group0`, `escape` and `createGroup`.
    root: Option<NodeId>,
    /// `predicate`: the predicate `escape` leaves for a class escape.
    predicate: Option<CharPredicate>,
    nodes: Nodes,
}

/// `new Pattern(p, f)`: `Err` for Java's `PatternSyntaxException`; Java's
/// `IllegalArgumentException` for unknown flags is a panic.
// Java (JDK): java/util/regex/Pattern.java Pattern.<init>
pub(crate) fn compile(pattern: &[u16], f: i32) -> R<Compiled> {
    if (f & !super::ALL_FLAGS) != 0 {
        panic!("java.lang.IllegalArgumentException: Unknown flag 0x{f:x}");
    }
    let mut flags = f;
    // Reset group index count
    if (flags & UNICODE_CHARACTER_CLASS) != 0 {
        flags |= UNICODE_CASE;
    }
    let mut parser = Parser {
        flags0: flags,
        normalized_pattern: String::from_utf16_lossy(pattern),
        temp: Vec::new(),
        cursor: 0,
        pattern_length: 0,
        buffer: Vec::new(),
        named_groups: HashMap::new(),
        top_closure_nodes: Vec::new(),
        has_supplementary: false,
        has_group_ref: false,
        capturing_group_count: 1,
        local_count: 0,
        local_tcn_count: 0,
        root: None,
        predicate: None,
        nodes: Nodes::new(),
    };
    let (root, match_root) = if !pattern.is_empty() {
        parser.compile(pattern)?
    } else {
        let root = parser.nodes.new_start(LAST_ACCEPT, false);
        (root, LAST_ACCEPT)
    };
    Ok(Compiled {
        nodes: parser.nodes,
        root,
        match_root,
        capturing_group_count: parser.capturing_group_count,
        local_count: parser.local_count,
        local_tcn_count: parser.local_tcn_count,
        named_groups: parser.named_groups,
        flags,
        flags0: parser.flags0,
    })
}

/// `isSupplementary(ch)`: a supplementary code point or a surrogate.
fn is_supplementary(c: i32) -> bool {
    c >= ch::MIN_SUPPLEMENTARY_CODE_POINT
        || (ch::MIN_HIGH_SURROGATE..=ch::MAX_LOW_SURROGATE).contains(&(c & 0xFFFF)) && c < 0x10000
}

impl Parser {
    fn has(&self, f: i32) -> bool {
        (self.flags0 & f) != 0
    }

    fn t(&self, i: usize) -> i32 {
        self.temp[i]
    }

    /// `compile()`: (root, matchRoot).
    // Java (JDK): java/util/regex/Pattern.java Pattern.compile
    fn compile(&mut self, pattern: &[u16]) -> R<(NodeId, NodeId)> {
        // Handle canonical equivalences
        let units: Vec<u16> = if self.has(CANON_EQ) && !self.has(LITERAL) {
            super::normalizer::canon_eq_normalize(pattern)
        } else {
            pattern.to_vec()
        };
        // PatternSyntaxException's pattern (a lone surrogate shows as U+FFFD).
        self.normalized_pattern = String::from_utf16_lossy(&units);
        // Copy pattern to int array for convenience. Use double zero to terminate pattern.
        let cps = super::matcher::decode_code_points(&units);
        self.has_supplementary = cps.iter().any(|&c| is_supplementary(c));
        self.pattern_length = cps.len();
        self.temp = cps;
        self.temp.push(0);
        self.temp.push(0);
        if !self.has(LITERAL) {
            self.remove_qe_quoting();
        }
        // Allocate all temporary objects here.
        self.buffer = vec![0; 32];
        let match_root;
        if self.has(LITERAL) {
            // Literal pattern handling
            let n = self.pattern_length;
            let buf = self.temp[..n].to_vec();
            match_root = self.new_slice(&buf, n, self.has_supplementary);
            self.nodes.set_next(match_root, LAST_ACCEPT);
        } else {
            // Start recursive descent parsing
            match_root = self.expr(LAST_ACCEPT)?;
            // Check extra pattern characters
            if self.pattern_length != self.cursor {
                if self.peek() == ')' as i32 {
                    return Err(self.error("Unmatched closing ')'"));
                } else if self.cursor == self.pattern_length + 1
                    && self.t(self.pattern_length - 1) == '\\' as i32
                {
                    return Err(self.error("Unescaped trailing backslash"));
                } else {
                    return Err(self.error("Unexpected internal error"));
                }
            }
        }
        // Peephole optimization
        let root = match self.nodes.kind(match_root) {
            Kind::Slice { kind, .. } if kind.is_slice() => {
                let root = self.nodes.bnm_optimize(match_root);
                if root == match_root {
                    self.nodes.new_start(match_root, self.has_supplementary)
                } else {
                    root
                }
            }
            Kind::Begin | Kind::First { .. } => match_root,
            _ => self.nodes.new_start(match_root, self.has_supplementary),
        };
        // Optimize the greedy Loop to prevent exponential backtracking, IF there is no group
        // ref in this pattern. With a non-null localTCNCount, the matcher stores the failed
        // positions.
        if !self.has_group_ref {
            for &node in &self.top_closure_nodes.clone() {
                if let Kind::Loop { pos_index, .. } = &mut self.nodes.nodes[node].kind {
                    *pos_index = self.local_tcn_count as i32;
                    self.local_tcn_count += 1;
                }
            }
        }
        Ok((root, match_root))
    }

    // ---- the cursor ------------------------------------------------------------------------

    // Java (JDK): java/util/regex/Pattern.java Pattern.accept
    fn accept(&mut self, c: i32, s: &str) -> R<()> {
        let mut test_char = self.t(self.cursor);
        self.cursor += 1;
        if self.has(COMMENTS) {
            test_char = self.parse_past_whitespace(test_char);
        }
        if c != test_char {
            return Err(self.error(s));
        }
        Ok(())
    }

    fn mark(&mut self, c: i32) {
        let n = self.pattern_length;
        self.temp[n] = c;
    }

    fn peek(&mut self) -> i32 {
        let mut c = self.t(self.cursor);
        if self.has(COMMENTS) {
            c = self.peek_past_whitespace(c);
        }
        c
    }

    fn read(&mut self) -> i32 {
        let mut c = self.t(self.cursor);
        self.cursor += 1;
        if self.has(COMMENTS) {
            c = self.parse_past_whitespace(c);
        }
        c
    }

    fn next(&mut self) -> i32 {
        self.cursor += 1;
        let mut c = self.t(self.cursor);
        if self.has(COMMENTS) {
            c = self.peek_past_whitespace(c);
        }
        c
    }

    fn next_escaped(&mut self) -> i32 {
        self.cursor += 1;
        self.t(self.cursor)
    }

    // Java (JDK): java/util/regex/Pattern.java Pattern.peekPastWhitespace
    fn peek_past_whitespace(&mut self, c: i32) -> i32 {
        let mut c = c;
        while ascii::is_space(c) || c == '#' as i32 {
            while ascii::is_space(c) {
                self.cursor += 1;
                c = self.t(self.cursor);
            }
            if c == '#' as i32 {
                c = self.peek_past_line();
            }
        }
        c
    }

    // Java (JDK): java/util/regex/Pattern.java Pattern.parsePastWhitespace
    fn parse_past_whitespace(&mut self, c: i32) -> i32 {
        let mut c = c;
        while ascii::is_space(c) || c == '#' as i32 {
            while ascii::is_space(c) {
                c = self.t(self.cursor);
                self.cursor += 1;
            }
            if c == '#' as i32 {
                c = self.parse_past_line();
            }
        }
        c
    }

    // Java (JDK): java/util/regex/Pattern.java Pattern.parsePastLine
    fn parse_past_line(&mut self) -> i32 {
        let mut c = self.t(self.cursor);
        self.cursor += 1;
        while c != 0 && !self.is_line_separator(c) {
            c = self.t(self.cursor);
            self.cursor += 1;
        }
        if c == 0 && self.cursor > self.pattern_length {
            self.cursor = self.pattern_length;
            c = self.t(self.cursor);
            self.cursor += 1;
        }
        c
    }

    // Java (JDK): java/util/regex/Pattern.java Pattern.peekPastLine
    fn peek_past_line(&mut self) -> i32 {
        self.cursor += 1;
        let mut c = self.t(self.cursor);
        while c != 0 && !self.is_line_separator(c) {
            self.cursor += 1;
            c = self.t(self.cursor);
        }
        if c == 0 && self.cursor > self.pattern_length {
            self.cursor = self.pattern_length;
            c = self.t(self.cursor);
        }
        c
    }

    fn is_line_separator(&self, c: i32) -> bool {
        if self.has(UNIX_LINES) {
            c == '\n' as i32
        } else {
            c == '\n' as i32 || c == '\r' as i32 || (c | 1) == 0x2029 || c == 0x85
        }
    }

    // Java (JDK): java/util/regex/Pattern.java Pattern.skip
    fn skip(&mut self) -> i32 {
        let i = self.cursor;
        let c = self.t(i + 1);
        self.cursor = i + 2;
        c
    }

    fn unread(&mut self) {
        self.cursor -= 1;
    }

    // Java (JDK): java/util/regex/Pattern.java Pattern.error
    fn error(&self, s: &str) -> PatternSyntaxException {
        PatternSyntaxException {
            desc: s.to_string(),
            pattern: self.normalized_pattern.clone(),
            index: self.cursor as i32 - 1,
        }
    }

    fn find_supplementary(&self, start: usize, end: usize) -> bool {
        (start..end).any(|i| is_supplementary(self.t(i)))
    }

    // ---- RemoveQEQuoting ---------------------------------------------------------------------

    /// `RemoveQEQuoting()`: the `\Q...\E` sections, quoted.
    // Java (JDK): java/util/regex/Pattern.java Pattern.RemoveQEQuoting
    fn remove_qe_quoting(&mut self) {
        let p_len = self.pattern_length;
        let mut i = 0;
        while i + 1 < p_len {
            if self.t(i) != '\\' as i32 {
                i += 1;
            } else if self.t(i + 1) != 'Q' as i32 {
                i += 2;
            } else {
                break;
            }
        }
        if p_len == 0 || i >= p_len - 1 {
            // No \Q sequence found
            return;
        }
        let mut j = i;
        i += 2;
        let mut newtemp: Vec<i32> = self.temp[..j].to_vec();
        let mut in_quote = true;
        let mut begin_quote = true;
        while i < p_len {
            let c = self.t(i);
            i += 1;
            if !ascii::is_ascii(c) || ascii::is_alpha(c) {
                newtemp.push(c);
            } else if ascii::is_digit(c) {
                if begin_quote {
                    // A unicode escape \[0xu] could be before this quote, and we don't want
                    // this numeric char to processed as part of the escape.
                    newtemp.push('\\' as i32);
                    newtemp.push('x' as i32);
                    newtemp.push('3' as i32);
                }
                newtemp.push(c);
            } else if c != '\\' as i32 {
                if in_quote {
                    newtemp.push('\\' as i32);
                }
                newtemp.push(c);
            } else if in_quote {
                if self.t(i) == 'E' as i32 {
                    i += 1;
                    in_quote = false;
                } else {
                    newtemp.push('\\' as i32);
                    newtemp.push('\\' as i32);
                }
            } else if self.t(i) == 'Q' as i32 {
                i += 1;
                in_quote = true;
                begin_quote = true;
                continue;
            } else {
                newtemp.push(c);
                if i != p_len {
                    newtemp.push(self.t(i));
                    i += 1;
                }
            }
            begin_quote = false;
        }
        j = newtemp.len();
        self.pattern_length = j;
        newtemp.push(0); // double zero termination
        newtemp.push(0);
        self.temp = newtemp;
    }

    // ---- expr, sequence, atom ----------------------------------------------------------------

    /// `expr(end)`: the alternations.
    // Java (JDK): java/util/regex/Pattern.java Pattern.expr
    fn expr(&mut self, end: NodeId) -> R<NodeId> {
        let mut prev: Option<NodeId> = None;
        let mut first_tail: Option<NodeId> = None;
        let mut branch: Option<NodeId> = None;
        let mut branch_conn: Option<NodeId> = None;
        loop {
            let node = self.sequence(end)?;
            let node_tail = self.root; // double return
            if prev.is_none() {
                prev = Some(node);
                first_tail = node_tail;
            } else {
                // Branch
                let conn = match branch_conn {
                    Some(c) => c,
                    None => {
                        let c = self.nodes.add(Kind::BranchConn);
                        self.nodes.set_next(c, end);
                        branch_conn = Some(c);
                        c
                    }
                };
                let node = if node == end {
                    // if the node returned from sequence() is "end" we have an empty expr,
                    // set a null atom into the branch to indicate to go "next" directly.
                    None
                } else {
                    // the "tail.next" of each atom goes to branchConn
                    self.nodes.set_next(node_tail.expect("a tail"), conn);
                    Some(node)
                };
                if prev.is_some() && prev == branch {
                    if let Kind::Branch { atoms, .. } = &mut self.nodes.nodes[branch.unwrap()].kind
                    {
                        atoms.push(node);
                    }
                } else {
                    let first = if prev == Some(end) {
                        None
                    } else {
                        // the "tail.next" of each atom goes to branchConn
                        self.nodes.set_next(first_tail.expect("a tail"), conn);
                        prev
                    };
                    let b = self.nodes.add(Kind::Branch {
                        atoms: vec![first, node],
                        conn,
                    });
                    branch = Some(b);
                    prev = Some(b);
                }
            }
            if self.peek() != '|' as i32 {
                return Ok(prev.expect("a node"));
            }
            self.next();
        }
    }

    /// `sequence(end)`: the items of one alternative.
    // Java (JDK): java/util/regex/Pattern.java Pattern.sequence
    fn sequence(&mut self, end: NodeId) -> R<NodeId> {
        let mut head: Option<NodeId> = None;
        let mut tail: Option<NodeId> = None;
        loop {
            let c = self.peek();
            let node;
            match c {
                x if x == '(' as i32 => {
                    // Because group handles its own closure, we need to treat it differently
                    let Some(n) = self.group0()? else {
                        continue;
                    };
                    match tail {
                        None => head = Some(n),
                        Some(t) => self.nodes.set_next(t, n),
                    }
                    // Double return: Tail was returned in root
                    tail = self.root;
                    if head.is_none() {
                        head = Some(n);
                    }
                    continue;
                }
                x if x == '[' as i32 => {
                    let cls = self.clazz(true)?;
                    node = if self.has(CANON_EQ) && !self.has(LITERAL) {
                        self.nodes.add(Kind::NfcCharProperty { predicate: cls })
                    } else {
                        self.new_char_property(cls)
                    };
                }
                x if x == '\\' as i32 => {
                    let c = self.next_escaped();
                    if c == 'p' as i32 || c == 'P' as i32 {
                        let mut one_letter = true;
                        let comp = c == 'P' as i32;
                        let c = self.next(); // Consume { if present
                        if c != '{' as i32 {
                            self.unread();
                        } else {
                            one_letter = false;
                        }
                        let fam = self.family(one_letter, comp)?;
                        node = if self.has(CANON_EQ) && !self.has(LITERAL) {
                            self.nodes.add(Kind::NfcCharProperty { predicate: fam })
                        } else {
                            self.new_char_property(fam)
                        };
                    } else {
                        self.unread();
                        node = self.atom()?;
                    }
                }
                x if x == '^' as i32 => {
                    self.next();
                    node = if self.has(MULTILINE) {
                        if self.has(UNIX_LINES) {
                            self.nodes.add(Kind::UnixCaret)
                        } else {
                            self.nodes.add(Kind::Caret)
                        }
                    } else {
                        self.nodes.add(Kind::Begin)
                    };
                }
                x if x == '$' as i32 => {
                    self.next();
                    let multiline = self.has(MULTILINE);
                    node = if self.has(UNIX_LINES) {
                        self.nodes.add(Kind::UnixDollar { multiline })
                    } else {
                        self.nodes.add(Kind::Dollar { multiline })
                    };
                }
                x if x == '.' as i32 => {
                    self.next();
                    let predicate = if self.has(DOTALL) {
                        p::all()
                    } else if self.has(UNIX_LINES) {
                        p::unix_dot()
                    } else {
                        p::dot()
                    };
                    node = self.nodes.add(Kind::CharProperty {
                        predicate,
                        bmp: false,
                    });
                }
                x if x == '|' as i32 || x == ')' as i32 => break,
                // Now interpreting dangling ] and } as literals
                x if x == ']' as i32 || x == '}' as i32 => {
                    node = self.atom()?;
                }
                x if x == '?' as i32 || x == '*' as i32 || x == '+' as i32 => {
                    self.next();
                    return Err(self.error(&format!(
                        "Dangling meta character '{}'",
                        char::from_u32(c as u32).unwrap_or('\u{FFFD}')
                    )));
                }
                0 if self.cursor >= self.pattern_length => break,
                _ => {
                    node = self.atom()?;
                }
            }
            let node = self.closure(node)?;
            match tail {
                None => {
                    head = Some(node);
                    tail = Some(node);
                }
                Some(t) => {
                    self.nodes.set_next(t, node);
                    tail = Some(node);
                }
            }
        }
        let Some(head) = head else {
            return Ok(end);
        };
        let tail = tail.expect("a tail");
        self.nodes.set_next(tail, end);
        self.root = Some(tail); // double return
        Ok(head)
    }

    /// `atom()`: a run of literal characters (a slice) or one escape.
    // Java (JDK): java/util/regex/Pattern.java Pattern.atom
    fn atom(&mut self) -> R<NodeId> {
        let mut first = 0usize;
        let mut prev: isize = -1;
        let mut has_supplementary = false;
        let mut c = self.peek();
        loop {
            match c {
                x if x == '*' as i32 || x == '+' as i32 || x == '?' as i32 || x == '{' as i32 => {
                    if first > 1 {
                        self.cursor = prev as usize; // Unwind one character
                        first -= 1;
                    }
                    break;
                }
                x if x == '$' as i32
                    || x == '.' as i32
                    || x == '^' as i32
                    || x == '(' as i32
                    || x == '[' as i32
                    || x == '|' as i32
                    || x == ')' as i32 =>
                {
                    break;
                }
                x if x == '\\' as i32 => {
                    let e = self.next_escaped();
                    if e == 'p' as i32 || e == 'P' as i32 {
                        // Property
                        if first > 0 {
                            // Slice is waiting; handle it first
                            self.unread();
                            break;
                        } else {
                            // No slice; just return the family node
                            let comp = e == 'P' as i32;
                            let mut one_letter = true;
                            let n = self.next(); // Consume { if present
                            if n != '{' as i32 {
                                self.unread();
                            } else {
                                one_letter = false;
                            }
                            let fam = self.family(one_letter, comp)?;
                            return Ok(if self.has(CANON_EQ) && !self.has(LITERAL) {
                                self.nodes.add(Kind::NfcCharProperty { predicate: fam })
                            } else {
                                self.new_char_property(fam)
                            });
                        }
                    }
                    self.unread();
                    prev = self.cursor as isize;
                    let e = self.escape(false, first == 0, false)?;
                    if e >= 0 {
                        self.append(e, first);
                        first += 1;
                        if is_supplementary(e) {
                            has_supplementary = true;
                        }
                        c = self.peek();
                        continue;
                    } else if first == 0 {
                        return Ok(self.root.expect("an escape node"));
                    }
                    // Unwind meta escape sequence
                    self.cursor = prev as usize;
                    break;
                }
                0 if self.cursor >= self.pattern_length => break,
                _ => {
                    prev = self.cursor as isize;
                    self.append(c, first);
                    first += 1;
                    if is_supplementary(c) {
                        has_supplementary = true;
                    }
                    c = self.next();
                    continue;
                }
            }
        }
        if first == 1 {
            let pred = self.single(self.buffer[0]);
            Ok(self.new_char_property(pred))
        } else {
            let buf = self.buffer[..first].to_vec();
            Ok(self.new_slice(&buf, first, has_supplementary))
        }
    }

    fn append(&mut self, c: i32, index: usize) {
        if index >= self.buffer.len() {
            let len = self.buffer.len().max(1);
            self.buffer.resize((index + 1).max(len * 2), 0);
        }
        self.buffer[index] = c;
    }

    /// `ref(refNum)`: a back reference, the longest number of an existing group.
    // Java (JDK): java/util/regex/Pattern.java Pattern.ref
    fn back_ref(&mut self, ref_num: i32) -> NodeId {
        let mut ref_num = ref_num;
        loop {
            let c = self.peek();
            if ('0' as i32..='9' as i32).contains(&c) {
                let new_ref_num = ref_num * 10 + (c - '0' as i32);
                // Add another number if it doesn't make a group that doesn't exist
                if (self.capturing_group_count as i32) - 1 < new_ref_num {
                    break;
                }
                ref_num = new_ref_num;
                self.read();
            } else {
                break;
            }
        }
        self.has_group_ref = true;
        let group_index = (ref_num + ref_num) as usize;
        if self.has(CASE_INSENSITIVE) {
            self.nodes.add(Kind::CiBackRef {
                group_index,
                do_unicode_case: self.has(UNICODE_CASE),
            })
        } else {
            self.nodes.add(Kind::BackRef { group_index })
        }
    }

    /// `escape(inclass, create, isrange)`: the escaped char, or -1 for an escape that made a
    /// node (`root`) or a predicate (`predicate`).
    // Java (JDK): java/util/regex/Pattern.java Pattern.escape
    fn escape(&mut self, inclass: bool, create: bool, isrange: bool) -> R<i32> {
        let c = self.skip();
        let uc = self.has(UNICODE_CHARACTER_CLASS);
        let illegal = |s: &Self| Err(s.error("Illegal/unsupported escape sequence"));
        match char::from_u32(c as u32).unwrap_or('\0') {
            '0' => return self.o(),
            '1'..='9' => {
                if inclass {
                    return illegal(self);
                }
                if create {
                    let n = self.back_ref(c - '0' as i32);
                    self.root = Some(n);
                }
                return Ok(-1);
            }
            'A' => {
                if inclass {
                    return illegal(self);
                }
                if create {
                    self.root = Some(self.nodes.add(Kind::Begin));
                }
                return Ok(-1);
            }
            'B' => {
                if inclass {
                    return illegal(self);
                }
                if create {
                    self.root = Some(self.nodes.add(Kind::Bound {
                        ty: BOUND_NONE,
                        use_uword: uc,
                    }));
                }
                return Ok(-1);
            }
            'D' => {
                if create {
                    let pr = if uc { p::digit() } else { p::ascii_digit() }.negate();
                    self.class_escape(pr, inclass);
                }
                return Ok(-1);
            }
            'G' => {
                if inclass {
                    return illegal(self);
                }
                if create {
                    self.root = Some(self.nodes.add(Kind::LastMatch));
                }
                return Ok(-1);
            }
            'H' => {
                if create {
                    self.class_escape(p::horiz_ws().negate(), inclass);
                }
                return Ok(-1);
            }
            'N' => return self.named_char(),
            'R' => {
                if inclass {
                    return illegal(self);
                }
                if create {
                    self.root = Some(self.nodes.add(Kind::LineEnding));
                }
                return Ok(-1);
            }
            'S' => {
                if create {
                    let pr = if uc {
                        p::white_space()
                    } else {
                        p::ascii_space()
                    }
                    .negate();
                    self.class_escape(pr, inclass);
                }
                return Ok(-1);
            }
            'V' => {
                if create {
                    self.class_escape(p::vert_ws().negate(), inclass);
                }
                return Ok(-1);
            }
            'W' => {
                if create {
                    let pr = if uc { p::word() } else { p::ascii_word() }.negate();
                    self.class_escape(pr, inclass);
                }
                return Ok(-1);
            }
            'X' => {
                if inclass {
                    return illegal(self);
                }
                if create {
                    self.root = Some(self.nodes.add(Kind::XGrapheme));
                }
                return Ok(-1);
            }
            'Z' => {
                if inclass {
                    return illegal(self);
                }
                if create {
                    self.root = Some(if self.has(UNIX_LINES) {
                        self.nodes.add(Kind::UnixDollar { multiline: false })
                    } else {
                        self.nodes.add(Kind::Dollar { multiline: false })
                    });
                }
                return Ok(-1);
            }
            'a' => return Ok(0x07),
            'b' => {
                if inclass {
                    return illegal(self);
                }
                if create {
                    if self.peek() == '{' as i32 {
                        if self.skip() == 'g' as i32 {
                            if self.read() == '}' as i32 {
                                self.root = Some(self.nodes.add(Kind::GraphemeBound));
                                return Ok(-1);
                            }
                            return illegal(self); // error missing trailing }
                        }
                        self.unread();
                        self.unread();
                    }
                    self.root = Some(self.nodes.add(Kind::Bound {
                        ty: BOUND_BOTH,
                        use_uword: uc,
                    }));
                }
                return Ok(-1);
            }
            'c' => return self.c(),
            'd' => {
                if create {
                    let pr = if uc { p::digit() } else { p::ascii_digit() };
                    self.class_escape(pr, inclass);
                }
                return Ok(-1);
            }
            'e' => return Ok(0x1B),
            'f' => return Ok(0x0C),
            'h' => {
                if create {
                    self.class_escape(p::horiz_ws(), inclass);
                }
                return Ok(-1);
            }
            'k' => {
                if inclass {
                    return illegal(self);
                }
                if self.read() != '<' as i32 {
                    return Err(self.error("\\k is not followed by '<' for named capturing group"));
                }
                let first = self.read();
                let name = self.groupname(first)?;
                let Some(&number) = self.named_groups.get(&name) else {
                    return Err(
                        self.error(&format!("named capturing group <{name}> does not exist"))
                    );
                };
                if create {
                    self.has_group_ref = true;
                    let group_index = number + number;
                    self.root = Some(if self.has(CASE_INSENSITIVE) {
                        self.nodes.add(Kind::CiBackRef {
                            group_index,
                            do_unicode_case: self.has(UNICODE_CASE),
                        })
                    } else {
                        self.nodes.add(Kind::BackRef { group_index })
                    });
                }
                return Ok(-1);
            }
            'n' => return Ok('\n' as i32),
            'r' => return Ok('\r' as i32),
            's' => {
                if create {
                    let pr = if uc {
                        p::white_space()
                    } else {
                        p::ascii_space()
                    };
                    self.class_escape(pr, inclass);
                }
                return Ok(-1);
            }
            't' => return Ok('\t' as i32),
            'u' => return self.u(),
            'v' => {
                // '\v' was implemented as VT/0x0B in releases < 1.8 (though never
                // documented). In JDK8 '\v' is specified as a predefined character class for
                // all vertical whitespace characters. So [-1, root=VertWS node] pair is
                // returned (instead of a single 0x0B). This breaks the range if '\v' is used
                // as the start or end value, such as [\v-...] or [...-\v], in which a single
                // definite value (0x0B) is expected. For compatibility concern '\013'/0x0B is
                // returned if isrange.
                if isrange {
                    return Ok(0x0B);
                }
                if create {
                    self.class_escape(p::vert_ws(), inclass);
                }
                return Ok(-1);
            }
            'w' => {
                if create {
                    let pr = if uc { p::word() } else { p::ascii_word() };
                    self.class_escape(pr, inclass);
                }
                return Ok(-1);
            }
            'x' => return self.x(),
            'z' => {
                if inclass {
                    return illegal(self);
                }
                if create {
                    self.root = Some(self.nodes.add(Kind::End));
                }
                return Ok(-1);
            }
            'C' | 'E' | 'F' | 'I' | 'J' | 'K' | 'L' | 'M' | 'O' | 'P' | 'Q' | 'T' | 'U' | 'Y'
            | 'g' | 'i' | 'j' | 'l' | 'm' | 'o' | 'p' | 'q' | 'y' => {}
            _ => return Ok(c),
        }
        illegal(self)
    }

    /// The class escapes' `predicate = ...; if (!inclass) root = newCharProperty(predicate);`.
    fn class_escape(&mut self, predicate: CharPredicate, inclass: bool) {
        self.predicate = Some(predicate.clone());
        if !inclass {
            self.root = Some(self.new_char_property(predicate));
        }
    }

    // ---- character classes -----------------------------------------------------------------

    /// `clazz(consume)`: a `[...]` class.
    // Java (JDK): java/util/regex/Pattern.java Pattern.clazz
    fn clazz(&mut self, consume: bool) -> R<CharPredicate> {
        let mut prev: Option<CharPredicate> = None;
        let mut curr: Option<CharPredicate> = None;
        let bits = BitClass::new();
        let mut is_neg = false;
        let mut has_bits = false;
        let mut c = self.next();
        // Negates if first char in a class, otherwise literal
        if c == '^' as i32 && self.t(self.cursor - 1) == '[' as i32 {
            c = self.next();
            is_neg = true;
        }
        loop {
            match c {
                x if x == '[' as i32 => {
                    let cur = self.clazz(true)?;
                    prev = Some(match prev {
                        None => cur.clone(),
                        Some(pr) => pr.union(&cur),
                    });
                    curr = Some(cur);
                    c = self.peek();
                    continue;
                }
                x if x == '&' as i32 => {
                    c = self.next();
                    if c == '&' as i32 {
                        c = self.next();
                        let mut right: Option<CharPredicate> = None;
                        while c != ']' as i32 && c != '&' as i32 {
                            if c == '[' as i32 {
                                let cl = self.clazz(true)?;
                                right = Some(match right {
                                    None => cl,
                                    Some(r) => r.union(&cl),
                                });
                            } else {
                                // abc&&def
                                self.unread();
                                let cl = self.clazz(false)?;
                                right = Some(match right {
                                    None => cl,
                                    Some(r) => r.union(&cl),
                                });
                            }
                            c = self.peek();
                        }
                        if has_bits {
                            // bits used, union has high precedence
                            match &prev {
                                None => {
                                    prev = Some(bits.predicate());
                                    curr = Some(bits.predicate());
                                }
                                Some(pr) => prev = Some(pr.union(&bits.predicate())),
                            }
                            has_bits = false;
                        }
                        if right.is_some() {
                            curr = right.clone();
                        }
                        match &prev {
                            None => match right {
                                None => return Err(self.error("Bad class syntax")),
                                Some(r) => prev = Some(r),
                            },
                            Some(pr) => {
                                let Some(cu) = &curr else {
                                    return Err(self.error("Bad intersection syntax"));
                                };
                                prev = Some(pr.and(cu));
                            }
                        }
                    } else {
                        // treat as a literal &
                        self.unread();
                        let r = self.range(&bits)?;
                        self.class_item(r, &mut prev, &mut has_bits);
                        curr = None;
                        c = self.peek();
                        continue;
                    }
                    continue;
                }
                0 if self.cursor >= self.pattern_length => {
                    return Err(self.error("Unclosed character class"));
                }
                x if x == ']' as i32 => {
                    if prev.is_some() || has_bits {
                        if consume {
                            self.next();
                        }
                        let mut result = match prev {
                            None => bits.predicate(),
                            Some(pr) => {
                                if has_bits {
                                    pr.union(&bits.predicate())
                                } else {
                                    pr
                                }
                            }
                        };
                        if is_neg {
                            result = result.negate();
                        }
                        return Ok(result);
                    }
                }
                _ => {}
            }
            let r = self.range(&bits)?;
            curr = r.clone();
            self.class_item(r, &mut prev, &mut has_bits);
            c = self.peek();
        }
    }

    /// The end of `clazz`'s loop: `curr = range(bits); if (curr == null) hasBits = true; else
    /// prev = prev == null ? curr : prev != curr ? prev.union(curr) : prev`.
    fn class_item(
        &self,
        curr: Option<CharPredicate>,
        prev: &mut Option<CharPredicate>,
        has_bits: &mut bool,
    ) {
        match curr {
            None => *has_bits = true, // the bits used
            Some(cu) => {
                *prev = Some(match prev.take() {
                    None => cu,
                    Some(pr) => {
                        if pr.same(&cu) {
                            pr
                        } else {
                            pr.union(&cu)
                        }
                    }
                });
            }
        }
    }

    /// `bitsOrSingle(bits, ch)`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.bitsOrSingle
    fn bits_or_single(&mut self, bits: &BitClass, c: i32) -> Option<CharPredicate> {
        // Bits can only handle codepoints in [u+0000-u+00ff] range. Use "single" node instead
        // of bits when dealing with unicode case folding for codepoints listed below.
        if c < 256
            && !(self.has(CASE_INSENSITIVE)
                && self.has(UNICODE_CASE)
                && (c == 0xff
                    || c == 0xb5
                    || c == 0x49
                    || c == 0x69
                    || c == 0x53
                    || c == 0x73
                    || c == 0x4b
                    || c == 0x6b
                    || c == 0xc5
                    || c == 0xe5))
        {
            bits.add(c, self.flags0);
            return None;
        }
        Some(self.single(c))
    }

    /// `single(ch)`: a predicate for one char.
    // Java (JDK): java/util/regex/Pattern.java Pattern.single
    fn single(&self, c: i32) -> CharPredicate {
        if self.has(CASE_INSENSITIVE) {
            if self.has(UNICODE_CASE) {
                let upper = ch::to_upper_case(c);
                let lower = ch::to_lower_case(upper);
                // Unicode case insensitive matches
                if upper != lower {
                    return p::single_u(lower);
                }
            } else if ascii::is_ascii(c) {
                let lower = ascii::to_lower(c);
                let upper = ascii::to_upper(c);
                if lower != upper {
                    return p::single_i(lower, upper);
                }
            }
        }
        if is_supplementary(c) {
            return p::single_s(c);
        }
        p::single(c) // Match a given BMP character
    }

    /// `range(bits)`: one item of a class: a char (in `bits`, `None`), a range, an escape or a
    /// property.
    // Java (JDK): java/util/regex/Pattern.java Pattern.range
    fn range(&mut self, bits: &BitClass) -> R<Option<CharPredicate>> {
        let mut c = self.peek();
        if c == '\\' as i32 {
            c = self.next_escaped();
            if c == 'p' as i32 || c == 'P' as i32 {
                // A property
                let comp = c == 'P' as i32;
                let mut one_letter = true;
                // Consume { if present
                c = self.next();
                if c != '{' as i32 {
                    self.unread();
                } else {
                    one_letter = false;
                }
                return Ok(Some(self.family(one_letter, comp)?));
            } else {
                // ordinary escape
                let isrange = self.t(self.cursor + 1) == '-' as i32;
                self.unread();
                c = self.escape(true, true, isrange)?;
                if c == -1 {
                    return Ok(self.predicate.clone());
                }
            }
        } else {
            self.next();
        }
        if c >= 0 {
            if self.peek() == '-' as i32 {
                let end_range = self.t(self.cursor + 1);
                if end_range == '[' as i32 {
                    return Ok(self.bits_or_single(bits, c));
                }
                if end_range != ']' as i32 {
                    self.next();
                    let mut m = self.peek();
                    if m == '\\' as i32 {
                        m = self.escape(true, false, true)?;
                    } else {
                        self.next();
                    }
                    if m < c {
                        return Err(self.error("Illegal character range"));
                    }
                    return Ok(Some(if self.has(CASE_INSENSITIVE) {
                        if self.has(UNICODE_CASE) {
                            p::ci_range_u(c, m)
                        } else {
                            p::ci_range(c, m)
                        }
                    } else {
                        p::range(c, m)
                    }));
                }
            }
            return Ok(self.bits_or_single(bits, c));
        }
        Err(self.error(&format!(
            "Unexpected character '{}'",
            String::from_utf16_lossy(&[c as u16])
        )))
    }

    /// `family(singleLetter, isComplement)`: a `\p{...}` / `\P{...}` property.
    // Java (JDK): java/util/regex/Pattern.java Pattern.family
    fn family(&mut self, single_letter: bool, is_complement: bool) -> R<CharPredicate> {
        self.next();
        let mut name: String;
        if single_letter {
            let c = self.t(self.cursor);
            name = code_points_to_string(&[c]);
            self.read();
        } else {
            let i = self.cursor;
            self.mark('}' as i32);
            while self.read() != '}' as i32 {}
            self.mark(0);
            let j = self.cursor;
            if j > self.pattern_length {
                return Err(self.error("Unclosed character family"));
            }
            if i + 1 >= j {
                return Err(self.error("Empty character family"));
            }
            name = code_points_to_string(&self.temp[i..j - 1]);
        }
        let ci = self.has(CASE_INSENSITIVE);
        let p = if let Some(eq) = name.find('=') {
            // property construct \p{name=value}
            let value = name[eq + 1..].to_string();
            name = java_to_lower_english(&name[..eq]);
            let p = match name.as_str() {
                "sc" | "script" => p::for_unicode_script(&value),
                "blk" | "block" => p::for_unicode_block(&value),
                "gc" | "general_category" => p::for_property(&value, ci),
                _ => None,
            };
            match p {
                Some(p) => p,
                None => {
                    return Err(self.error(&format!(
                        "Unknown Unicode property {{name=<{name}>, value=<{value}>}}"
                    )));
                }
            }
        } else {
            let p = if let Some(block) = name.strip_prefix("In") {
                // \p{InBlockName}
                p::for_unicode_block(block)
            } else if let Some(short_name) = name.strip_prefix("Is") {
                // \p{IsGeneralCategory} and \p{IsScriptName}
                p::for_unicode_property(short_name, ci)
                    .or_else(|| p::for_property(short_name, ci))
                    .or_else(|| p::for_unicode_script(short_name))
            } else {
                let mut p = None;
                if self.has(UNICODE_CHARACTER_CLASS) {
                    p = p::for_posix_name(&name, ci);
                }
                p.or_else(|| p::for_property(&name, ci))
            };
            match p {
                Some(p) => p,
                None => {
                    return Err(self.error(&format!("Unknown character property name {{{name}}}")));
                }
            }
        };
        if is_complement {
            // it might be too expensive to detect if a complement of CharProperty can match
            // "certain" supplementary. So just go with StartS.
            self.has_supplementary = true;
            return Ok(p.negate());
        }
        Ok(p)
    }

    /// `newCharProperty(p)`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.newCharProperty
    fn new_char_property(&mut self, p: CharPredicate) -> NodeId {
        let bmp = p.bmp;
        if !bmp {
            self.has_supplementary = true;
        }
        self.nodes.add(Kind::CharProperty { predicate: p, bmp })
    }

    /// `groupname(ch)`: a group name; it starts with a Latin letter.
    // Java (JDK): java/util/regex/Pattern.java Pattern.groupname
    fn groupname(&mut self, c: i32) -> R<String> {
        let mut c = c;
        let mut units: Vec<u16> = Vec::new();
        if !ascii::is_alpha(c) {
            return Err(self.error("capturing group name does not start with a Latin letter"));
        }
        loop {
            units.push(c as u16);
            c = self.read();
            if !ascii::is_type(c, ascii::ALNUM) {
                break;
            }
        }
        if c != '>' as i32 {
            return Err(self.error("named capturing group is missing trailing '>'"));
        }
        Ok(String::from_utf16_lossy(&units))
    }

    // ---- groups and closures ---------------------------------------------------------------

    /// `group0()`: a group and its closure; `None` for an inline flag group alone.
    // Java (JDK): java/util/regex/Pattern.java Pattern.group0
    fn group0(&mut self) -> R<Option<NodeId>> {
        let mut capturing_group = false;
        let mut head: NodeId;
        let mut tail: NodeId;
        let save = self.flags0;
        let save_tcn_count = self.top_closure_nodes.len();
        self.root = None;
        let mut c = self.next();
        if c == '?' as i32 {
            c = self.skip();
            match char::from_u32(c as u32).unwrap_or('\0') {
                ':' => {
                    // (?:xxx) pure group
                    head = self.create_group(true);
                    tail = self.root.unwrap();
                    let e = self.expr(tail)?;
                    self.nodes.set_next(head, e);
                }
                '=' | '!' => {
                    // (?=xxx) and (?!xxx) lookahead
                    head = self.create_group(true);
                    tail = self.root.unwrap();
                    let e = self.expr(tail)?;
                    self.nodes.set_next(head, e);
                    head = if c == '=' as i32 {
                        self.nodes.add(Kind::Pos { cond: head })
                    } else {
                        self.nodes.add(Kind::Neg { cond: head })
                    };
                    tail = head;
                }
                '>' => {
                    // (?>xxx) independent group
                    head = self.create_group(true);
                    tail = self.root.unwrap();
                    let e = self.expr(tail)?;
                    self.nodes.set_next(head, e);
                    head = self.nodes.add(Kind::Ques {
                        atom: head,
                        qtype: Qtype::Independent,
                    });
                    tail = head;
                }
                '<' => {
                    // (?<xxx) look behind
                    c = self.read();
                    if c != '=' as i32 && c != '!' as i32 {
                        // named capturing group
                        let name = self.groupname(c)?;
                        if self.named_groups.contains_key(&name) {
                            return Err(self.error(&format!(
                                "Named capturing group <{name}> is already defined"
                            )));
                        }
                        capturing_group = true;
                        head = self.create_group(false);
                        tail = self.root.unwrap();
                        self.named_groups
                            .insert(name, self.capturing_group_count - 1);
                        let e = self.expr(tail)?;
                        self.nodes.set_next(head, e);
                    } else {
                        let start = self.cursor;
                        head = self.create_group(true);
                        tail = self.root.unwrap();
                        let e = self.expr(tail)?;
                        self.nodes.set_next(head, e);
                        self.nodes.set_next(tail, LOOK_BEHIND_END);
                        let mut info = TreeInfo::new();
                        self.nodes.study(head, &mut info);
                        if !info.max_valid {
                            return Err(self.error(
                                "Look-behind group does not have an obvious maximum length",
                            ));
                        }
                        let has_supplementary = self.find_supplementary(start, self.pattern_length);
                        head = self.nodes.add(Kind::Behind {
                            cond: head,
                            rmax: info.max_length,
                            rmin: info.min_length,
                            supplementary: has_supplementary,
                            negated: c != '=' as i32,
                        });
                        tail = head;
                        // clear all top-closure-nodes inside lookbehind
                        if save_tcn_count < self.top_closure_nodes.len() {
                            self.top_closure_nodes.truncate(save_tcn_count);
                        }
                    }
                }
                '$' | '@' => return Err(self.error("Unknown group type")),
                _ => {
                    // (?xxx:) inlined match flags
                    self.unread();
                    self.add_flag();
                    c = self.read();
                    if c == ')' as i32 {
                        return Ok(None); // Inline modifier only
                    }
                    if c != ':' as i32 {
                        return Err(self.error("Unknown inline modifier"));
                    }
                    head = self.create_group(true);
                    tail = self.root.unwrap();
                    let e = self.expr(tail)?;
                    self.nodes.set_next(head, e);
                }
            }
        } else {
            // (xxx) a regular group
            capturing_group = true;
            head = self.create_group(false);
            tail = self.root.unwrap();
            let e = self.expr(tail)?;
            self.nodes.set_next(head, e);
        }

        self.accept(')' as i32, "Unclosed group")?;
        self.flags0 = save;

        // Check for quantifiers
        let node = self.closure(head)?;
        if node == head {
            // No closure
            self.root = Some(tail);
            return Ok(Some(node)); // Dual return
        }
        if head == tail {
            // Zero length assertion
            self.root = Some(node);
            return Ok(Some(node)); // Dual return
        }

        // have group closure, clear all inner closure nodes from the top list (no backtracking
        // stopper optimization for inner
        if save_tcn_count < self.top_closure_nodes.len() {
            self.top_closure_nodes.truncate(save_tcn_count);
        }

        match self.nodes.kind(node).clone() {
            Kind::Ques { qtype, .. } => {
                if qtype == Qtype::Possessive {
                    self.root = Some(node);
                    return Ok(Some(node));
                }
                let conn = self.nodes.add(Kind::BranchConn);
                self.nodes.set_next(tail, conn);
                tail = conn;
                head = if qtype == Qtype::Greedy {
                    self.nodes.add(Kind::Branch {
                        atoms: vec![Some(head), None],
                        conn: tail,
                    })
                } else {
                    // Reluctant quantifier
                    self.nodes.add(Kind::Branch {
                        atoms: vec![None, Some(head)],
                        conn: tail,
                    })
                };
                self.root = Some(tail);
                Ok(Some(head))
            }
            Kind::Curly {
                qtype, cmin, cmax, ..
            } => {
                if qtype == Qtype::Possessive {
                    self.root = Some(node);
                    return Ok(Some(node));
                }
                // Discover if the group is deterministic
                let mut info = TreeInfo::new();
                if self.nodes.study(head, &mut info) {
                    // Deterministic
                    let Kind::GroupTail {
                        local_index,
                        group_index,
                    } = *self.nodes.kind(tail)
                    else {
                        unreachable!("the tail of a group is a GroupTail");
                    };
                    let atom = self.nodes.next(head);
                    head = self.nodes.add(Kind::GroupCurly {
                        atom,
                        qtype,
                        cmin,
                        cmax,
                        local_index,
                        group_index,
                        capture: capturing_group,
                    });
                    self.root = Some(head);
                    Ok(Some(head))
                } else {
                    // Non-deterministic
                    let Kind::GroupHead { local_index: temp } = *self.nodes.kind(head) else {
                        unreachable!("a group starts with a GroupHead");
                    };
                    let lazy = qtype != Qtype::Greedy;
                    let lp = self.nodes.add(Kind::Loop {
                        body: head,
                        count_index: self.local_count,
                        begin_index: temp,
                        cmin,
                        cmax,
                        pos_index: -1,
                        lazy,
                    });
                    if !lazy && cmax == MAX_REPS {
                        self.top_closure_nodes.push(lp);
                    }
                    let prolog = self.nodes.add(Kind::Prolog { loop_node: lp });
                    self.local_count += 1;
                    self.nodes.set_next(tail, lp);
                    self.root = Some(lp);
                    Ok(Some(prolog)) // Dual return
                }
            }
            _ => Err(self.error("Internal logic error")),
        }
    }

    /// `createGroup(anonymous)`: a `GroupHead`, with its `GroupTail` in `root`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.createGroup
    fn create_group(&mut self, anonymous: bool) -> NodeId {
        let local_index = self.local_count;
        self.local_count += 1;
        let mut group_index = 0;
        if !anonymous {
            group_index = self.capturing_group_count;
            self.capturing_group_count += 1;
        }
        let head = self.nodes.add(Kind::GroupHead { local_index });
        let tail = self.nodes.add(Kind::GroupTail {
            local_index,
            group_index: group_index + group_index,
        });
        self.root = Some(tail);
        head
    }

    /// `addFlag()`: the flags of an inline `(?...)`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.addFlag
    fn add_flag(&mut self) {
        let mut c = self.peek();
        loop {
            match char::from_u32(c as u32).unwrap_or('\0') {
                'i' => self.flags0 |= CASE_INSENSITIVE,
                'm' => self.flags0 |= MULTILINE,
                's' => self.flags0 |= DOTALL,
                'd' => self.flags0 |= UNIX_LINES,
                'u' => self.flags0 |= UNICODE_CASE,
                'c' => self.flags0 |= CANON_EQ,
                'x' => self.flags0 |= COMMENTS,
                'U' => self.flags0 |= UNICODE_CHARACTER_CLASS | UNICODE_CASE,
                '-' => {
                    // subFlag then fall through
                    self.next();
                    self.sub_flag();
                    return;
                }
                _ => return,
            }
            c = self.next();
        }
    }

    /// `subFlag()`: the flags after `-` in an inline `(?...)`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.subFlag
    fn sub_flag(&mut self) {
        let mut c = self.peek();
        loop {
            match char::from_u32(c as u32).unwrap_or('\0') {
                'i' => self.flags0 &= !CASE_INSENSITIVE,
                'm' => self.flags0 &= !MULTILINE,
                's' => self.flags0 &= !DOTALL,
                'd' => self.flags0 &= !UNIX_LINES,
                'u' => self.flags0 &= !UNICODE_CASE,
                'c' => self.flags0 &= !CANON_EQ,
                'x' => self.flags0 &= !COMMENTS,
                'U' => self.flags0 &= !(UNICODE_CHARACTER_CLASS | UNICODE_CASE),
                _ => return,
            }
            c = self.next();
        }
    }

    // Java (JDK): java/util/regex/Pattern.java Pattern.qtype
    fn qtype(&mut self) -> Qtype {
        let c = self.next();
        if c == '?' as i32 {
            self.next();
            Qtype::Lazy
        } else if c == '+' as i32 {
            self.next();
            Qtype::Possessive
        } else {
            Qtype::Greedy
        }
    }

    /// `curly(prev, cmin)`: `*` and `+`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.curly
    fn curly(&mut self, prev: NodeId, cmin: i32) -> NodeId {
        let qtype = self.qtype();
        if qtype == Qtype::Greedy
            && let Kind::CharProperty { predicate, bmp } = self.nodes.kind(prev)
        {
            let (predicate, bmp) = (predicate.clone(), *bmp);
            return self.nodes.add(Kind::CharPropertyGreedy {
                predicate,
                cmin,
                bmp,
            });
        }
        self.nodes.add(Kind::Curly {
            atom: prev,
            qtype,
            cmin,
            cmax: MAX_REPS,
        })
    }

    /// `closure(prev)`: the quantifier after an item, if any.
    // Java (JDK): java/util/regex/Pattern.java Pattern.closure
    fn closure(&mut self, prev: NodeId) -> R<NodeId> {
        let c = self.peek();
        match c {
            x if x == '?' as i32 => {
                let qtype = self.qtype();
                Ok(self.nodes.add(Kind::Ques { atom: prev, qtype }))
            }
            x if x == '*' as i32 => Ok(self.curly(prev, 0)),
            x if x == '+' as i32 => Ok(self.curly(prev, 1)),
            x if x == '{' as i32 => {
                let mut c = self.skip();
                if ascii::is_digit(c) {
                    let mut cmin: i32 = 0;
                    let cmax: i32;
                    let overflow = |s: &Self| Err(s.error("Illegal repetition range"));
                    loop {
                        match cmin
                            .checked_mul(10)
                            .and_then(|v| v.checked_add(c - '0' as i32))
                        {
                            Some(v) => cmin = v,
                            None => return overflow(self),
                        }
                        c = self.read();
                        if !ascii::is_digit(c) {
                            break;
                        }
                    }
                    if c == ',' as i32 {
                        c = self.read();
                        if c == '}' as i32 {
                            self.unread();
                            return Ok(self.curly(prev, cmin));
                        } else {
                            let mut m: i32 = 0;
                            while ascii::is_digit(c) {
                                match m
                                    .checked_mul(10)
                                    .and_then(|v| v.checked_add(c - '0' as i32))
                                {
                                    Some(v) => m = v,
                                    None => return overflow(self),
                                }
                                c = self.read();
                            }
                            cmax = m;
                        }
                    } else {
                        cmax = cmin;
                    }
                    if c != '}' as i32 {
                        return Err(self.error("Unclosed counted closure"));
                    }
                    if cmax < cmin {
                        return Err(self.error("Illegal repetition range"));
                    }
                    self.unread();
                    let qtype = self.qtype();
                    Ok(if cmin == 0 && cmax == 1 {
                        self.nodes.add(Kind::Ques { atom: prev, qtype })
                    } else {
                        self.nodes.add(Kind::Curly {
                            atom: prev,
                            qtype,
                            cmin,
                            cmax,
                        })
                    })
                } else {
                    Err(self.error("Illegal repetition"))
                }
            }
            _ => Ok(prev),
        }
    }

    // ---- escapes ---------------------------------------------------------------------------

    /// `c()`: a control char `\cX`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.c
    fn c(&mut self) -> R<i32> {
        if self.cursor < self.pattern_length {
            return Ok(self.read() ^ 64);
        }
        Err(self.error("Illegal control escape sequence"))
    }

    /// `o()`: an octal escape `\0n`, `\0nn`, `\0mnn`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.o
    fn o(&mut self) -> R<i32> {
        let oct = |v: i32, hi: char| ((v - '0' as i32) | (hi as i32 - v)) >= 0;
        let n = self.read();
        if oct(n, '7') {
            let m = self.read();
            if oct(m, '7') {
                let o = self.read();
                if oct(o, '7') && oct(n, '3') {
                    return Ok((n - '0' as i32) * 64 + (m - '0' as i32) * 8 + (o - '0' as i32));
                }
                self.unread();
                return Ok((n - '0' as i32) * 8 + (m - '0' as i32));
            }
            self.unread();
            return Ok(n - '0' as i32);
        }
        Err(self.error("Illegal octal escape sequence"))
    }

    /// `x()`: a hexadecimal escape `\xhh` or `\x{h...h}`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.x
    fn x(&mut self) -> R<i32> {
        let mut n = self.read();
        if ascii::is_hex_digit(n) {
            let m = self.read();
            if ascii::is_hex_digit(m) {
                return Ok(ascii::to_digit(n) * 16 + ascii::to_digit(m));
            }
        } else if n == '{' as i32 && {
            let pk = self.peek();
            ascii::is_hex_digit(pk)
        } {
            let mut c: i32 = 0;
            loop {
                n = self.read();
                if !ascii::is_hex_digit(n) {
                    break;
                }
                c = (c << 4) + ascii::to_digit(n);
                if c > ch::MAX_CODE_POINT {
                    return Err(self.error("Hexadecimal codepoint is too big"));
                }
            }
            if n != '}' as i32 {
                return Err(self.error("Unclosed hexadecimal escape sequence"));
            }
            return Ok(c);
        }
        Err(self.error("Illegal hexadecimal escape sequence"))
    }

    // Java (JDK): java/util/regex/Pattern.java Pattern.uxxxx
    fn uxxxx(&mut self) -> R<i32> {
        let mut n = 0;
        for _ in 0..4 {
            let c = self.read();
            if !ascii::is_hex_digit(c) {
                return Err(self.error("Illegal Unicode escape sequence"));
            }
            n = n * 16 + ascii::to_digit(c);
        }
        Ok(n)
    }

    /// `u()`: `\uhhhh`, a surrogate pair of two of them as one code point.
    // Java (JDK): java/util/regex/Pattern.java Pattern.u
    fn u(&mut self) -> R<i32> {
        let n = self.uxxxx()?;
        if super::matcher::is_high_surrogate(n) {
            let cur = self.cursor;
            if self.read() == '\\' as i32 && self.read() == 'u' as i32 {
                let n2 = self.uxxxx()?;
                if super::matcher::is_low_surrogate(n2) {
                    return Ok(super::matcher::to_code_point(n, n2));
                }
            }
            self.cursor = cur;
        }
        Ok(n)
    }

    /// `N()`: `\N{name}`, the code point of a Unicode character name.
    // Java (JDK): java/util/regex/Pattern.java Pattern.N
    fn named_char(&mut self) -> R<i32> {
        if self.read() == '{' as i32 {
            let i = self.cursor;
            while self.read() != '}' as i32 {
                if self.cursor >= self.pattern_length {
                    return Err(self.error("Unclosed character name escape sequence"));
                }
            }
            let name = code_points_to_string(&self.temp[i..self.cursor - 1]);
            return match super::char_names::code_point_of(&name) {
                Some(cp) => Ok(cp),
                None => Err(self.error(&format!("Unknown character name [{name}]"))),
            };
        }
        Err(self.error("Illegal character name escape sequence"))
    }

    /// `newSlice(buf, count, hasSupplementary)`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.newSlice
    fn new_slice(&mut self, buf: &[i32], count: usize, has_supplementary: bool) -> NodeId {
        let buf = &buf[..count];
        let (kind, buffer) = if self.has(CASE_INSENSITIVE) {
            if self.has(UNICODE_CASE) {
                let tmp: Vec<i32> = buf
                    .iter()
                    .map(|&c| ch::to_lower_case(ch::to_upper_case(c)))
                    .collect();
                (
                    if has_supplementary {
                        SliceKind::SliceUS
                    } else {
                        SliceKind::SliceU
                    },
                    tmp,
                )
            } else {
                let tmp: Vec<i32> = buf.iter().map(|&c| ascii::to_lower(c)).collect();
                (
                    if has_supplementary {
                        SliceKind::SliceIS
                    } else {
                        SliceKind::SliceI
                    },
                    tmp,
                )
            }
        } else {
            (
                if has_supplementary {
                    SliceKind::SliceS
                } else {
                    SliceKind::Slice
                },
                buf.to_vec(),
            )
        };
        let _ = ACCEPT;
        self.nodes.add(Kind::Slice { kind, buffer })
    }
}

/// `new String(int[] codePoints, offset, count)` (a lone surrogate is kept as a unit; Rust
/// strings cannot hold one, so it becomes U+FFFD, which no property or name matches either).
fn code_points_to_string(cps: &[i32]) -> String {
    let mut units: Vec<u16> = Vec::new();
    for &c in cps {
        if c >= 0x10000 {
            let c = c - 0x10000;
            units.push((0xD800 + (c >> 10)) as u16);
            units.push((0xDC00 + (c & 0x3FF)) as u16);
        } else {
            units.push(c as u16);
        }
    }
    String::from_utf16_lossy(&units)
}

/// `String.toLowerCase(Locale.ENGLISH)` of a property key (`sc`, `blk`, `gc` and their long
/// forms are ASCII; another key only needs to stay unequal to them).
fn java_to_lower_english(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).collect()
}
