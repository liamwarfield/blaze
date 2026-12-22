//! The causes of a partial reevaluation of a node that opted into it.

use crate::{ClassToInstanceMapSkyKeyComputeState, SkyKey, SkyKeyComputeState};
use parking_lot::Mutex;
use std::sync::Arc;

/// Holds the causes for which a node that opted into partial reevaluation is evaluated again.
///
/// A function reaches it through its compute state: nodes that opt into partial reevaluation
/// keep their compute states in a [`ClassToInstanceMapSkyKeyComputeState`].
///
/// A mailbox is in one of three states: freshly initialized, holding causes for the node's
/// partial reevaluation, or empty of them (see [`Kind`]). The name follows actor models, where
/// workers exchange messages kept in mailboxes until they are read.
///
/// PORT: the evaluator side (`signal`, `enqueued_not_by_deps`, called by
/// `NodeEntryVisitor.enqueuePartialReevaluation` and `ParallelEvaluatorContext`) comes with
/// partial reevaluation in the evaluator, restart plan stage 0b.
// Java: com/google/devtools/build/skyframe/PartialReevaluationMailbox.java:48 PartialReevaluationMailbox
pub struct PartialReevaluationMailbox {
    state: Mutex<MailboxState>,
}

struct MailboxState {
    /// `None` only before the first [`PartialReevaluationMailbox::get_mail`].
    signaled_deps: Option<Vec<SkyKey>>,
    other: bool,
}

/// The general states of a mailbox.
// Java: com/google/devtools/build/skyframe/PartialReevaluationMailbox.java:59 PartialReevaluationMailbox.Kind
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The node reads its mailbox for the first time, or its data was dropped (memory pressure,
    /// another node completing in error). A function that sees it evaluates from scratch; its
    /// other compute state is freshly initialized too.
    FreshlyInitialized,
    /// A nonempty set of causes for the reevaluation (see [`Causes`]).
    Causes,
    /// No causes. Reading a mailbox empties it: it is not freshly initialized again unless
    /// Skyframe drops its compute state. A reevaluation may see it even at its first read: a dep
    /// that completes may add its key while the parent is reevaluating, and the parent then reads
    /// the cause in that run; the reevaluation the dep schedules afterwards (needed when the add
    /// came too late) may find the mailbox empty.
    Empty,
}

/// A mailbox's state when read: freshly initialized, empty, or the causes it held.
///
/// PORT: Java's `@AutoOneOf(Kind.class)` class is this enum; its factories `ofFreshlyInitialized`,
/// `ofEmpty` and `ofCauses` are the variants, and its package-private accessors
/// `freshlyInitialized()` and `empty()` (which only check the kind) are matched instead.
// Java: com/google/devtools/build/skyframe/PartialReevaluationMailbox.java:100 PartialReevaluationMailbox.Mail
// Java: com/google/devtools/build/skyframe/PartialReevaluationMailbox.java:109 PartialReevaluationMailbox.Mail.ofFreshlyInitialized
// Java: com/google/devtools/build/skyframe/PartialReevaluationMailbox.java:113 PartialReevaluationMailbox.Mail.ofEmpty
// Java: com/google/devtools/build/skyframe/PartialReevaluationMailbox.java:117 PartialReevaluationMailbox.Mail.ofCauses
// PORT: skipped, an AutoOneOf accessor that only checks the kind (the enum variant is matched): PartialReevaluationMailbox.Mail.freshlyInitialized, PartialReevaluationMailbox.Mail.empty
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mail {
    FreshlyInitialized,
    Empty,
    Causes(Causes),
}

impl Mail {
    // Java: com/google/devtools/build/skyframe/PartialReevaluationMailbox.java:101 PartialReevaluationMailbox.Mail.kind
    pub fn kind(&self) -> Kind {
        match self {
            Mail::FreshlyInitialized => Kind::FreshlyInitialized,
            Mail::Empty => Kind::Empty,
            Mail::Causes(_) => Kind::Causes,
        }
    }

    /// The causes of a [`Kind::Causes`] mail.
    ///
    /// PORT: on a mail of another kind Java's generated accessor throws
    /// `UnsupportedOperationException`; this panics.
    // Java: com/google/devtools/build/skyframe/PartialReevaluationMailbox.java:107 PartialReevaluationMailbox.Mail.causes
    pub fn causes(&self) -> &Causes {
        match self {
            Mail::Causes(causes) => causes,
            other => panic!("causes() of a {:?} mail", other.kind()),
        }
    }
}

/// A nonempty set of causes for a node's partial reevaluation.
///
/// A dep that the parent requested and found not done has its key added to the parent's mailbox
/// once it completes and before it signals the parent ([`Causes::signaled_deps`]).
///
/// Skyframe may also enqueue a node for other reasons: an external dep (`dependOnFuture`) that
/// completes, or a `Reset` returned by its function. Some of these drop the node's compute state
/// (a `Reset` does), and so its mailbox, which then reads freshly initialized. Where the mailbox
/// is kept (an external dep completing), a flag is set in it ([`Causes::other`]) telling the
/// function to make what progress it can: check its futures, check whether the deps it requested
/// are done, or start from scratch.
// Java: com/google/devtools/build/skyframe/PartialReevaluationMailbox.java:148 PartialReevaluationMailbox.Causes
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Causes {
    signaled_deps: Vec<SkyKey>,
    other: bool,
}

impl Causes {
    // Java: com/google/devtools/build/skyframe/PartialReevaluationMailbox.java:153 PartialReevaluationMailbox.Causes.create
    // PORT: skipped, a null check of a record component (a `Vec` is never null): PartialReevaluationMailbox.Causes.<init>
    fn create(signaled_deps: Vec<SkyKey>, other: bool) -> Self {
        Causes {
            signaled_deps,
            other,
        }
    }

    /// The keys of the deps requested earlier that have completed since the mailbox was last
    /// read.
    pub fn signaled_deps(&self) -> &[SkyKey] {
        &self.signaled_deps
    }

    /// Whether Skyframe enqueued the reevaluation for a reason other than a dep that completed
    /// normally (whose key would be in [`Causes::signaled_deps`]).
    pub fn other(&self) -> bool {
        self.other
    }
}

impl PartialReevaluationMailbox {
    // Java: com/google/devtools/build/skyframe/PartialReevaluationMailbox.java:158 PartialReevaluationMailbox.<init>
    fn new() -> Self {
        PartialReevaluationMailbox {
            state: Mutex::new(MailboxState {
                signaled_deps: None,
                other: false,
            }),
        }
    }

    // Java: com/google/devtools/build/skyframe/PartialReevaluationMailbox.java:160 PartialReevaluationMailbox.from
    pub fn from(compute_state: &ClassToInstanceMapSkyKeyComputeState) -> Arc<Self> {
        compute_state.get_instance(PartialReevaluationMailbox::new)
    }

    /// Records that `dep` signalled the node, which opted into partial reevaluation.
    // Java: com/google/devtools/build/skyframe/PartialReevaluationMailbox.java:166 PartialReevaluationMailbox.signal
    #[allow(dead_code)] // stage 0b: partial reevaluation in the evaluator calls it.
    pub(crate) fn signal(&self, dep: SkyKey) {
        if let Some(signaled_deps) = &mut self.state.lock().signaled_deps {
            signaled_deps.push(dep);
        }
    }

    /// Records that the node, which opted into partial reevaluation, was enqueued for a reason
    /// other than a dep signalling it.
    // Java: com/google/devtools/build/skyframe/PartialReevaluationMailbox.java:176 PartialReevaluationMailbox.enqueuedNotByDeps
    #[allow(dead_code)] // stage 0b: partial reevaluation in the evaluator calls it.
    pub(crate) fn enqueued_not_by_deps(&self) {
        self.state.lock().other = true;
    }

    /// Takes the current causes of the node's partial reevaluation, leaving the mailbox empty.
    // Java: com/google/devtools/build/skyframe/PartialReevaluationMailbox.java:181 PartialReevaluationMailbox.getMail
    pub fn get_mail(&self) -> Mail {
        let (signaled_deps, other) = {
            let mut state = self.state.lock();
            let signaled_deps = state.signaled_deps.replace(vec![]);
            let other = std::mem::replace(&mut state.other, false);
            (signaled_deps, other)
        };
        let Some(signaled_deps) = signaled_deps else {
            return Mail::FreshlyInitialized;
        };
        if signaled_deps.is_empty() && !other {
            return Mail::Empty;
        }
        Mail::Causes(Causes::create(signaled_deps, other))
    }
}

impl SkyKeyComputeState for PartialReevaluationMailbox {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Key, SkyFunctionName};

    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    struct Dep(&'static str);
    impl Key for Dep {
        type Value = ();
        const FUNCTION: SkyFunctionName = SkyFunctionName("MAILBOX_TEST");
        const HERMETICITY: crate::FunctionHermeticity = crate::FunctionHermeticity::Hermetic;
    }

    // PORT: Blaze only. The three states of `getMail`: freshly initialized at the first read
    // (signals before it are not kept), then the causes since the last read, then empty.
    #[test]
    fn get_mail_reads_and_empties_the_mailbox() {
        let state = ClassToInstanceMapSkyKeyComputeState::new();
        let mailbox = PartialReevaluationMailbox::from(&state);
        assert!(Arc::ptr_eq(
            &mailbox,
            &PartialReevaluationMailbox::from(&state)
        ));
        mailbox.signal(SkyKey::new(Dep("before")));
        assert_eq!(mailbox.get_mail(), Mail::FreshlyInitialized);
        assert_eq!(mailbox.get_mail().kind(), Kind::Empty);
        mailbox.signal(SkyKey::new(Dep("a")));
        mailbox.signal(SkyKey::new(Dep("b")));
        let mail = mailbox.get_mail();
        assert_eq!(mail.kind(), Kind::Causes);
        assert_eq!(
            mail.causes().signaled_deps(),
            &[SkyKey::new(Dep("a")), SkyKey::new(Dep("b"))]
        );
        assert!(!mail.causes().other());
        mailbox.enqueued_not_by_deps();
        let mail = mailbox.get_mail();
        assert!(mail.causes().signaled_deps().is_empty());
        assert!(mail.causes().other());
        assert_eq!(mailbox.get_mail(), Mail::Empty);
    }
}
