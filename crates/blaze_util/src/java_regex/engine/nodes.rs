//! The node graph of `java.util.regex.Pattern` (JDK 25.0.2): the node classes, `TreeInfo` and
//! `study`, `BnM.optimize`. Java links nodes by reference (with cycles through `Loop`); here they
//! live in an arena and link by index. The matching half of each class is in
//! [`super::matcher`].
// Java (JDK): java/util/regex/Pattern.java Pattern.Node

use super::predicates::CharPredicate;

/// An index into [`Pattern::nodes`](super::Pattern).
pub(crate) type NodeId = usize;

/// `Pattern.accept`: the shared `Node` that ends a match.
pub(crate) const ACCEPT: NodeId = 0;
/// `Pattern.lastAccept`: the shared `LastNode`.
pub(crate) const LAST_ACCEPT: NodeId = 1;
/// `LookBehindEndNode.INSTANCE`.
pub(crate) const LOOK_BEHIND_END: NodeId = 2;

/// `Pattern.MAX_REPS`.
pub(crate) const MAX_REPS: i32 = 0x7FFF_FFFF;

/// `Pattern.Qtype`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Qtype {
    Greedy,
    Lazy,
    Possessive,
    Independent,
}

/// `Bound.LEFT` / `RIGHT` / `BOTH` / `NONE`.
pub(crate) const BOUND_LEFT: i32 = 0x1;
pub(crate) const BOUND_RIGHT: i32 = 0x2;
pub(crate) const BOUND_BOTH: i32 = 0x3;
pub(crate) const BOUND_NONE: i32 = 0x4;

/// The node classes, with their fields.
#[derive(Clone, Debug)]
pub(crate) enum Kind {
    /// `Node` (the plain accepting node).
    Accept,
    /// `LastNode`.
    LastAccept,
    /// `LookBehindEndNode`.
    LookBehindEnd,
    /// `Start` / `StartS` (`supplementary`).
    Start {
        min_length: i32,
        supplementary: bool,
    },
    Begin,
    End,
    Caret,
    UnixCaret,
    LastMatch,
    Dollar {
        multiline: bool,
    },
    UnixDollar {
        multiline: bool,
    },
    LineEnding,
    /// `CharProperty` / `BmpCharProperty` (`bmp`).
    CharProperty {
        predicate: CharPredicate,
        bmp: bool,
    },
    NfcCharProperty {
        predicate: CharPredicate,
    },
    XGrapheme,
    GraphemeBound,
    /// The slice nodes (`Slice`, `SliceI`, `SliceU`, `SliceS`, `SliceIS`, `SliceUS`).
    Slice {
        kind: SliceKind,
        buffer: Vec<i32>,
    },
    Ques {
        atom: NodeId,
        qtype: Qtype,
    },
    /// `CharPropertyGreedy` / `BmpCharPropertyGreedy` (`bmp`).
    CharPropertyGreedy {
        predicate: CharPredicate,
        cmin: i32,
        bmp: bool,
    },
    Curly {
        atom: NodeId,
        qtype: Qtype,
        cmin: i32,
        cmax: i32,
    },
    GroupCurly {
        atom: NodeId,
        qtype: Qtype,
        cmin: i32,
        cmax: i32,
        local_index: usize,
        group_index: usize,
        capture: bool,
    },
    BranchConn,
    Branch {
        atoms: Vec<Option<NodeId>>,
        conn: NodeId,
    },
    GroupHead {
        local_index: usize,
    },
    GroupTail {
        local_index: usize,
        group_index: usize,
    },
    Prolog {
        loop_node: NodeId,
    },
    /// `Loop` / `LazyLoop` (`lazy`).
    Loop {
        body: NodeId,
        count_index: usize,
        begin_index: usize,
        cmin: i32,
        cmax: i32,
        pos_index: i32,
        lazy: bool,
    },
    BackRef {
        group_index: usize,
    },
    CiBackRef {
        group_index: usize,
        do_unicode_case: bool,
    },
    First {
        atom: NodeId,
    },
    Pos {
        cond: NodeId,
    },
    Neg {
        cond: NodeId,
    },
    /// `Behind` / `BehindS` / `NotBehind` / `NotBehindS`.
    Behind {
        cond: NodeId,
        rmax: i32,
        rmin: i32,
        supplementary: bool,
        negated: bool,
    },
    Bound {
        ty: i32,
        use_uword: bool,
    },
    /// `BnM` / `BnMS` (`supplementary`, with `lengthInChars`).
    BnM {
        buffer: Vec<i32>,
        last_occ: Vec<i32>,
        opto_sft: Vec<i32>,
        supplementary: bool,
        length_in_chars: i32,
    },
}

/// Which slice class a slice node is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SliceKind {
    Slice,
    SliceI,
    SliceU,
    SliceS,
    SliceIS,
    SliceUS,
}

impl SliceKind {
    /// `instanceof Slice` (`SliceS extends Slice`).
    pub(crate) fn is_slice(self) -> bool {
        matches!(self, SliceKind::Slice | SliceKind::SliceS)
    }
}

/// One node: its class, its fields and `next`.
#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub(crate) kind: Kind,
    /// `next` (`Node()` sets it to `Pattern.accept`).
    pub(crate) next: NodeId,
}

/// `Pattern.TreeInfo`.
// Java (JDK): java/util/regex/Pattern.java Pattern.TreeInfo
#[derive(Clone, Copy, Debug)]
pub(crate) struct TreeInfo {
    pub(crate) min_length: i32,
    pub(crate) max_length: i32,
    pub(crate) max_valid: bool,
    pub(crate) deterministic: bool,
}

impl TreeInfo {
    pub(crate) fn new() -> TreeInfo {
        TreeInfo {
            min_length: 0,
            max_length: 0,
            max_valid: true,
            deterministic: true,
        }
    }

    pub(crate) fn reset(&mut self) {
        *self = TreeInfo::new();
    }
}

/// The node arena of one pattern.
#[derive(Clone, Debug)]
pub(crate) struct Nodes {
    pub(crate) nodes: Vec<Node>,
}

impl Nodes {
    /// The arena with the shared nodes `accept`, `lastAccept` and `LookBehindEndNode.INSTANCE`.
    pub(crate) fn new() -> Nodes {
        Nodes {
            nodes: vec![
                Node {
                    kind: Kind::Accept,
                    next: ACCEPT,
                },
                Node {
                    kind: Kind::LastAccept,
                    next: ACCEPT,
                },
                Node {
                    kind: Kind::LookBehindEnd,
                    next: ACCEPT,
                },
            ],
        }
    }

    /// A new node of `kind` with `next = accept`.
    pub(crate) fn add(&mut self, kind: Kind) -> NodeId {
        self.nodes.push(Node { kind, next: ACCEPT });
        self.nodes.len() - 1
    }

    pub(crate) fn kind(&self, id: NodeId) -> &Kind {
        &self.nodes[id].kind
    }

    pub(crate) fn next(&self, id: NodeId) -> NodeId {
        self.nodes[id].next
    }

    pub(crate) fn set_next(&mut self, id: NodeId, next: NodeId) {
        self.nodes[id].next = next;
    }

    /// `new Start(node)` / `new StartS(node)`: studies `node` for its minimum length.
    // Java (JDK): java/util/regex/Pattern.java Pattern.Start.<init>
    pub(crate) fn new_start(&mut self, node: NodeId, supplementary: bool) -> NodeId {
        let mut info = TreeInfo::new();
        self.study(node, &mut info);
        let id = self.add(Kind::Start {
            min_length: info.min_length,
            supplementary,
        });
        self.set_next(id, node);
        id
    }

    /// `node.study(info)`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.Node.study
    pub(crate) fn study(&self, id: NodeId, info: &mut TreeInfo) -> bool {
        let next = self.nodes[id].next;
        match &self.nodes[id].kind {
            Kind::Accept | Kind::LastAccept | Kind::LookBehindEnd => self.default_study(id, info),
            Kind::Start { .. } => {
                self.study(next, info);
                info.max_valid = false;
                info.deterministic = false;
                false
            }
            Kind::Dollar { .. } | Kind::UnixDollar { .. } => {
                self.study(next, info);
                info.deterministic
            }
            Kind::LineEnding => {
                info.min_length = info.min_length.wrapping_add(1);
                info.max_length = info.max_length.wrapping_add(2);
                self.study(next, info)
            }
            Kind::CharProperty { .. } => {
                info.min_length = info.min_length.wrapping_add(1);
                info.max_length = info.max_length.wrapping_add(1);
                self.study(next, info)
            }
            Kind::NfcCharProperty { .. } | Kind::XGrapheme => {
                info.min_length = info.min_length.wrapping_add(1);
                info.deterministic = false;
                self.study(next, info)
            }
            Kind::Slice { buffer, .. } => {
                let len = buffer.len() as i32;
                info.min_length = info.min_length.wrapping_add(len);
                info.max_length = info.max_length.wrapping_add(len);
                self.study(next, info)
            }
            Kind::Ques { atom, qtype } => {
                if *qtype != Qtype::Independent {
                    let min_l = info.min_length;
                    self.study(*atom, info);
                    info.min_length = min_l;
                    info.deterministic = false;
                    self.study(next, info)
                } else {
                    self.study(*atom, info);
                    self.study(next, info)
                }
            }
            Kind::CharPropertyGreedy { cmin, .. } => {
                info.min_length = info.min_length.wrapping_add(*cmin);
                if info.max_valid {
                    info.max_length = info.max_length.wrapping_add(MAX_REPS);
                }
                info.deterministic = false;
                self.study(next, info)
            }
            Kind::Curly {
                atom, cmin, cmax, ..
            }
            | Kind::GroupCurly {
                atom, cmin, cmax, ..
            } => {
                let min_l = info.min_length;
                let max_l = info.max_length;
                let max_v = info.max_valid;
                let detm = info.deterministic;
                info.reset();
                self.study(*atom, info);
                let mut temp = info.min_length.wrapping_mul(*cmin).wrapping_add(min_l);
                if temp < min_l {
                    temp = 0xFFFFFFF; // a bound no match length reaches
                }
                info.min_length = temp;
                if max_v & info.max_valid {
                    let temp = info.max_length.wrapping_mul(*cmax).wrapping_add(max_l);
                    info.max_length = temp;
                    if temp < max_l {
                        info.max_valid = false;
                    }
                } else {
                    info.max_valid = false;
                }
                if info.deterministic && cmin == cmax {
                    info.deterministic = detm;
                } else {
                    info.deterministic = false;
                }
                self.study(next, info)
            }
            Kind::BranchConn => info.deterministic,
            Kind::Branch { atoms, conn } => {
                let mut min_l = info.min_length;
                let mut max_l = info.max_length;
                let mut max_v = info.max_valid;
                let mut min_l2 = i32::MAX; // starts above any real length
                let mut max_l2 = -1;
                for atom in atoms {
                    info.reset();
                    if let Some(atom) = atom {
                        self.study(*atom, info);
                    }
                    min_l2 = min_l2.min(info.min_length);
                    max_l2 = max_l2.max(info.max_length);
                    max_v = max_v & info.max_valid;
                }
                min_l = min_l.wrapping_add(min_l2);
                max_l = max_l.wrapping_add(max_l2);
                info.reset();
                self.study(self.nodes[*conn].next, info);
                info.min_length = info.min_length.wrapping_add(min_l);
                info.max_length = info.max_length.wrapping_add(max_l);
                info.max_valid &= max_v;
                info.deterministic = false;
                false
            }
            Kind::Prolog { loop_node } => self.study(*loop_node, info),
            Kind::Loop { .. } => {
                info.max_valid = false;
                info.deterministic = false;
                false
            }
            Kind::BackRef { .. } | Kind::CiBackRef { .. } => {
                info.max_valid = false;
                self.study(next, info)
            }
            Kind::First { atom } => {
                self.study(*atom, info);
                info.max_valid = false;
                info.deterministic = false;
                self.study(next, info)
            }
            Kind::BnM { buffer, .. } => {
                info.min_length = info.min_length.wrapping_add(buffer.len() as i32);
                info.max_valid = false;
                self.study(next, info)
            }
            Kind::Begin
            | Kind::End
            | Kind::Caret
            | Kind::UnixCaret
            | Kind::LastMatch
            | Kind::GraphemeBound
            | Kind::GroupHead { .. }
            | Kind::GroupTail { .. }
            | Kind::Pos { .. }
            | Kind::Neg { .. }
            | Kind::Behind { .. }
            | Kind::Bound { .. } => self.default_study(id, info),
        }
    }

    /// `Node.study`: `next.study(info)`, or `info.deterministic` at the end of a chain. (Java's
    /// `next` is never null in a compiled pattern; the shared nodes' `next` is `accept` itself,
    /// whose `next` is `accept` too, so the chain ends at the shared nodes here.)
    fn default_study(&self, id: NodeId, info: &mut TreeInfo) -> bool {
        if matches!(
            self.nodes[id].kind,
            Kind::Accept | Kind::LastAccept | Kind::LookBehindEnd
        ) {
            // Java: accept.next is null (the static nodes are made with next = accept before
            // accept exists), so study returns info.deterministic.
            return info.deterministic;
        }
        self.study(self.nodes[id].next, info)
    }

    /// `BnM.optimize(node)`: a `BnM` / `BnMS` for a `Slice` / `SliceS` of at least 4 chars,
    /// else `node`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.BnM.optimize
    pub(crate) fn bnm_optimize(&mut self, node: NodeId) -> NodeId {
        let (src, supplementary) = match &self.nodes[node].kind {
            Kind::Slice { kind, buffer } if kind.is_slice() => {
                (buffer.clone(), *kind == SliceKind::SliceS)
            }
            _ => return node,
        };
        let pattern_length = src.len();
        if pattern_length < 4 {
            return node;
        }
        let mut last_occ = vec![0i32; 128];
        let mut opto_sft = vec![0i32; pattern_length];
        for (i, &c) in src.iter().enumerate() {
            last_occ[(c & 0x7F) as usize] = i as i32 + 1;
        }
        // NEXT: for (i = patternLength; i > 0; i--) { ... }
        let mut i = pattern_length;
        'next: while i > 0 {
            let mut j = pattern_length - 1;
            while j >= i {
                if src[j] == src[j - i] {
                    opto_sft[j - 1] = i as i32;
                } else {
                    i -= 1;
                    continue 'next;
                }
                j -= 1;
            }
            while j > 0 {
                j -= 1;
                opto_sft[j] = i as i32;
            }
            i -= 1;
        }
        opto_sft[pattern_length - 1] = 1;
        let length_in_chars = src.iter().map(|&cp| char_count(cp)).sum();
        let next = self.nodes[node].next;
        let id = self.add(Kind::BnM {
            buffer: src,
            last_occ,
            opto_sft,
            supplementary,
            length_in_chars,
        });
        self.set_next(id, next);
        id
    }
}

/// `Character.charCount(cp)`.
pub(crate) fn char_count(cp: i32) -> i32 {
    if cp >= 0x10000 { 2 } else { 1 }
}
