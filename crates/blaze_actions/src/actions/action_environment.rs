//! Port of `lib/actions/ActionEnvironment.java`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Weak};

use blaze_util::{FastHashMap, Fingerprint};
use indexmap::{IndexMap, IndexSet};
use parking_lot::Mutex;

/// Environment variables for build or test actions.
///
/// The action environment consists of two parts.
///
/// 1. All the environment variables with a fixed value, stored in a map.
/// 2. All the environment variables inherited from the client environment, stored in a set.
///
/// Inherited environment variables must be declared in the Action interface (see
/// `Action#getClientEnvironmentVariables`), so that the dependency on the client environment is
/// known to the execution framework for correct incremental builds.
///
/// By splitting the environment, we can handle environment variable changes more efficiently -
/// the dependency of the action on the environment variable are tracked in Skyframe (and in the
/// action cache), such that Bazel knows exactly which actions it needs to rerun, and does not
/// have to reanalyze the entire dependency graph.
// Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:48 ActionEnvironment
// PORT: Java's three subclasses (Empty, Simple, Compound) are one enum whose Simple and Compound
// variants hold the interned instance; ImmutableMap/ImmutableSet iteration order (insertion
// order) is kept with IndexMap/IndexSet, whose `==` ignores order as Java's `equals` does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionEnvironment {
    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:155 ActionEnvironment.EmptyActionEnvironment
    Empty,
    Simple(Arc<SimpleActionEnvironment>),
    Compound(Arc<CompoundActionEnvironment>),
}

/// An `ActionEnvironment` that contains fixed and inherited variables.
// Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:177 ActionEnvironment.SimpleActionEnvironment
// Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:199 ActionEnvironment.SimpleActionEnvironment.equals
#[derive(Debug, PartialEq, Eq)]
pub struct SimpleActionEnvironment {
    fixed_env: Arc<IndexMap<String, String>>,
    inherited_env: IndexSet<String>,
}

/// An `ActionEnvironment` that adds fixed variables to a base environment.
// Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:215 ActionEnvironment.CompoundActionEnvironment
// Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:244 ActionEnvironment.CompoundActionEnvironment.equals
#[derive(Debug, PartialEq, Eq)]
pub struct CompoundActionEnvironment {
    base: Arc<ActionEnvironment>,
    fixed_vars: IndexMap<String, String>,
}

/// A weak interner: an equal value interned while an earlier one is alive gets the earlier one.
// Java: com/google/devtools/build/lib/concurrent/BlazeInterners.java:43 BlazeInterners.newWeakInterner
// PORT: an entry lives while some `Arc` holds it and is dropped with the last one; Java's entry
// lives until the garbage collector clears the weak reference, which happens at no fixed time.
// `hash` is supplied by the caller and must agree with `Eq`.
pub(crate) struct WeakInterner<T> {
    state: Mutex<WeakInternerState<T>>,
}

struct WeakInternerState<T> {
    buckets: FastHashMap<u64, Vec<Weak<T>>>,
    inserts_since_sweep: usize,
}

impl<T: Eq> WeakInterner<T> {
    const SWEEP_EVERY: usize = 4096;

    pub(crate) fn new() -> WeakInterner<T> {
        WeakInterner {
            state: Mutex::new(WeakInternerState {
                buckets: FastHashMap::default(),
                inserts_since_sweep: 0,
            }),
        }
    }

    /// Guava `Interner.intern`: the live instance equal to `value`, or `value` itself, interned.
    pub(crate) fn intern(&self, hash: u64, value: T) -> Arc<T> {
        let mut state = self.state.lock();
        let bucket = state.buckets.entry(hash).or_default();
        let mut found = None;
        bucket.retain(|w| match w.upgrade() {
            Some(a) => {
                if found.is_none() && *a == value {
                    found = Some(a);
                }
                true
            }
            None => false,
        });
        if let Some(a) = found {
            return a;
        }
        let a = Arc::new(value);
        bucket.push(Arc::downgrade(&a));
        state.inserts_since_sweep += 1;
        if state.inserts_since_sweep >= Self::SWEEP_EVERY {
            state.inserts_since_sweep = 0;
            state.buckets.retain(|_, b| {
                b.retain(|w| w.strong_count() > 0);
                !b.is_empty()
            });
        }
        a
    }
}

/// A hash of `map` that ignores order, as Java's `Map.hashCode` (the sum of the entries' hashes).
pub(crate) fn unordered_map_hash(map: &IndexMap<String, String>) -> u64 {
    map.iter().fold(map.len() as u64, |acc, entry| {
        acc.wrapping_add(blaze_util::fast_hash_one(&entry))
    })
}

fn unordered_set_hash(set: &IndexSet<String>) -> u64 {
    set.iter().fold(set.len() as u64, |acc, e| {
        acc.wrapping_add(blaze_util::fast_hash_one(e))
    })
}

// Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:210 ActionEnvironment.SimpleActionEnvironment.hashCode
// Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:255 ActionEnvironment.CompoundActionEnvironment.hashCode
fn environment_hash(env: &ActionEnvironment) -> u64 {
    match env {
        ActionEnvironment::Empty => 0,
        ActionEnvironment::Simple(s) => {
            unordered_map_hash(&s.fixed_env) ^ unordered_set_hash(&s.inherited_env).rotate_left(1)
        }
        ActionEnvironment::Compound(c) => {
            environment_hash(&c.base).rotate_left(7) ^ unordered_map_hash(&c.fixed_vars)
        }
    }
}

// Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:52 ActionEnvironment.actionEnvironmentInterner
// PORT: Java's one interner holds both subclasses; equal instances are always of one class, so
// one table per class gives the same answers.
static SIMPLE_INTERNER: std::sync::LazyLock<WeakInterner<SimpleActionEnvironment>> =
    std::sync::LazyLock::new(WeakInterner::new);
static COMPOUND_INTERNER: std::sync::LazyLock<WeakInterner<CompoundActionEnvironment>> =
    std::sync::LazyLock::new(WeakInterner::new);

fn intern_simple(
    fixed_env: Arc<IndexMap<String, String>>,
    inherited_env: IndexSet<String>,
) -> ActionEnvironment {
    let hash = unordered_map_hash(&fixed_env) ^ unordered_set_hash(&inherited_env).rotate_left(1);
    ActionEnvironment::Simple(SIMPLE_INTERNER.intern(
        hash,
        SimpleActionEnvironment {
            fixed_env,
            inherited_env,
        },
    ))
}

/// Java `ActionEnvironment.EMPTY`.
// Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:50 ActionEnvironment.EMPTY
pub const EMPTY: ActionEnvironment = ActionEnvironment::Empty;

impl ActionEnvironment {
    /// Creates a new action environment. The order in which the environments are combined is
    /// undefined, so callers need to take care that the key set of the `fixed_env` map and the
    /// set of `inherited_env` elements are disjoint.
    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:56 ActionEnvironment.create
    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:67 ActionEnvironment.create
    pub fn create(
        fixed_env: IndexMap<String, String>,
        inherited_env: IndexSet<String>,
    ) -> ActionEnvironment {
        ActionEnvironment::create_shared(Arc::new(fixed_env), inherited_env)
    }

    /// [`Self::create`] with a fixed map that may be shared (Java passes the `ImmutableMap`
    /// instance on, so the interned map and the environment hold one instance).
    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:67 ActionEnvironment.create
    pub(crate) fn create_shared(
        fixed_env: Arc<IndexMap<String, String>>,
        inherited_env: IndexSet<String>,
    ) -> ActionEnvironment {
        if fixed_env.is_empty() && inherited_env.is_empty() {
            return ActionEnvironment::Empty;
        }
        intern_simple(fixed_env, inherited_env)
    }

    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:56 ActionEnvironment.create
    pub fn create_fixed(fixed_env: IndexMap<String, String>) -> ActionEnvironment {
        ActionEnvironment::create(fixed_env, IndexSet::new())
    }

    /// Splits the given map into a map of variables with a fixed value, and a set of variables
    /// that should be inherited, the latter of which are identified by having a `null` value in
    /// the given map. Returns these two parts as a new `ActionEnvironment` instance.
    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:80 ActionEnvironment.split
    pub fn split<'a>(
        env: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
    ) -> ActionEnvironment {
        // Care needs to be taken that the two sets don't overlap - the order in which the two
        // parts are combined later is undefined.
        let mut fixed_env: BTreeMap<String, String> = BTreeMap::new();
        let mut inherited_env: BTreeSet<String> = BTreeSet::new();
        for (key, value) in env {
            match value {
                Some(v) => {
                    fixed_env.insert(key.to_string(), v.to_string());
                }
                None => {
                    inherited_env.insert(key.to_string());
                }
            }
        }
        ActionEnvironment::create(
            fixed_env.into_iter().collect(),
            inherited_env.into_iter().collect(),
        )
    }

    /// Returns the 'fixed' part of the environment, i.e., those environment variables that are set
    /// to fixed values and their values. This should only be used for testing and to compute the
    /// cache keys of actions. Use [`Self::resolve`] instead to get the complete environment.
    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:100 ActionEnvironment.getFixedEnv
    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:157 ActionEnvironment.EmptyActionEnvironment.getFixedEnv
    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:183 ActionEnvironment.SimpleActionEnvironment.getFixedEnv
    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:225 ActionEnvironment.CompoundActionEnvironment.getFixedEnv
    pub fn get_fixed_env(&self) -> IndexMap<String, String> {
        match self {
            ActionEnvironment::Empty => IndexMap::new(),
            ActionEnvironment::Simple(s) => (*s.fixed_env).clone(),
            // Java: ImmutableMap.builder().putAll(base).putAll(fixedVars).buildKeepingLast().
            // PORT: Guava's buildKeepingLast keeps each key at the position of its first
            // occurrence with the last value; IndexMap::insert does the same.
            ActionEnvironment::Compound(c) => {
                let mut m = c.base.get_fixed_env();
                for (k, v) in &c.fixed_vars {
                    m.insert(k.clone(), v.clone());
                }
                m
            }
        }
    }

    /// Returns the 'inherited' part of the environment, i.e., those environment variables that
    /// are inherited from the client environment and therefore have no fixed value here. This
    /// should only be used for testing and to compute the cache keys of actions. Use
    /// [`Self::resolve`] instead to get the complete environment.
    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:108 ActionEnvironment.getInheritedEnv
    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:162 ActionEnvironment.EmptyActionEnvironment.getInheritedEnv
    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:188 ActionEnvironment.SimpleActionEnvironment.getInheritedEnv
    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:233 ActionEnvironment.CompoundActionEnvironment.getInheritedEnv
    pub fn get_inherited_env(&self) -> IndexSet<String> {
        match self {
            ActionEnvironment::Empty => IndexSet::new(),
            ActionEnvironment::Simple(s) => s.inherited_env.clone(),
            ActionEnvironment::Compound(c) => c.base.get_inherited_env(),
        }
    }

    /// Returns an upper bound on the combined size of the fixed and inherited environments. A call
    /// to [`Self::resolve`] may add less entries than this number if environment variables are
    /// contained in both the fixed and the inherited environment.
    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:115 ActionEnvironment.estimatedSize
    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:167 ActionEnvironment.EmptyActionEnvironment.estimatedSize
    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:193 ActionEnvironment.SimpleActionEnvironment.estimatedSize
    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:238 ActionEnvironment.CompoundActionEnvironment.estimatedSize
    pub fn estimated_size(&self) -> usize {
        match self {
            ActionEnvironment::Empty => 0,
            ActionEnvironment::Simple(s) => s.fixed_env.len() + s.inherited_env.len(),
            ActionEnvironment::Compound(c) => c.base.estimated_size() + c.fixed_vars.len(),
        }
    }

    /// Resolves the action environment and adds the resulting entries to the given `result` map,
    /// by looking up any inherited env variables in the given `client_env`.
    ///
    /// We pass in a map to mutate to avoid creating and merging intermediate maps.
    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:123 ActionEnvironment.resolve
    pub fn resolve(
        &self,
        result: &mut IndexMap<String, String>,
        client_env: &IndexMap<String, String>,
    ) {
        for (k, v) in self.get_fixed_env() {
            result.insert(k, v);
        }
        for var in self.get_inherited_env() {
            if let Some(value) = client_env.get(&var) {
                result.insert(var, value.clone());
            }
        }
    }

    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:134 ActionEnvironment.addTo
    pub fn add_to(&self, f: &mut Fingerprint) {
        // Invariant: variable names and values are internal strings (see `fingerprint_util`).
        let fixed = self.get_fixed_env();
        f.add_string_map(fixed.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        let inherited = self.get_inherited_env();
        f.add_strings(inherited.iter());
    }

    /// Returns a copy of the environment with the given fixed variables added to it,
    /// *overwriting* any existing occurrences of those variables.
    // Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:143 ActionEnvironment.withAdditionalFixedVariables
    pub fn with_additional_fixed_variables(
        self: &Arc<Self>,
        fixed_vars: IndexMap<String, String>,
    ) -> Arc<ActionEnvironment> {
        if fixed_vars.is_empty() {
            return Arc::clone(self);
        }
        if **self == ActionEnvironment::Empty {
            return Arc::new(intern_simple(Arc::new(fixed_vars), IndexSet::new()));
        }
        let hash = environment_hash(self).rotate_left(7) ^ unordered_map_hash(&fixed_vars);
        Arc::new(ActionEnvironment::Compound(COMPOUND_INTERNER.intern(
            hash,
            CompoundActionEnvironment {
                base: Arc::clone(self),
                fixed_vars,
            },
        )))
    }
}
