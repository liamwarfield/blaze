//! Identity tokens for values that need an identity before they are exported (unexported
//! providers, rules, aspects, macros), and the owners those tokens carry.

use std::fmt;
use std::hash::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;
use std::sync::OnceLock;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use blaze_cmdline::Label;

/// Source of the ids of transient owners: each `create_transient` takes the next one, so two
/// transient owners are never equal (Java's `new Object()`, equal only to itself).
static NEXT_TRANSIENT_OWNER: AtomicU64 = AtomicU64::new(0);

/// The owner of a thread's [`SymbolGenerator`] (Java: the generator's `T owner`, any object).
///
/// The variants never compare equal to each other: Java's owners of different classes are never
/// `equals`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SymbolOwner {
    /// A fresh owner of `SymbolGenerator.createTransient()`, unique per generator.
    // Java: net/starlark/java/eval/SymbolGenerator.java:72 SymbolGenerator.createTransient
    Transient(u64),
    /// The label of the evaluated file, for the threads whose context sets one
    /// ([`crate::ThreadContext::with_file_label`]).
    ///
    /// PORT: Java's owners there are keyed by Skyframe keys (the package or package piece id,
    /// Package.java:602, :636, PackagePiece.java:317, :528; `MacroInstance.UniqueId`,
    /// MacroClass.java:420; the repo name, RepositoryFetchFunction.java:655). Blaze keeps the
    /// file label it used before; two evaluations of one file therefore share an owner, as the
    /// Java keys of one file do. A .bzl load thread has [`SymbolOwner::BzlLoad`] instead.
    Label(Label),
    /// The owner of a .bzl file's load thread (Java `BzlLoadThreadOwner`): the file's label and
    /// `key`, the `toString` of its `BzlLoadValue.Key` (which `StarlarkProvider.export`'s owner
    /// check prints). `key_class` is the simple name of the key's class (`KeyForBuild`,
    /// `KeyForBuiltins`, `KeyForBzlmod`, `KeyForBzlmodBootstrap`) and `is_build_prelude` its
    /// `isBuildPrelude()`: the parts of the key, besides the label, that `BzlLoadValue.Key.hashCode`
    /// reads (an exported provider's hash takes in its key's).
    ///
    /// PORT: Java's record also holds the module, so each evaluation is an owner of its own;
    /// here two evaluations of one key share an owner, and two keys of one file (a build key and
    /// a prelude or Bzlmod key) do not, as their Java records do not.
    // Java: com/google/devtools/build/lib/skyframe/BzlLoadThreadOwner.java:56 BzlLoadThreadOwner
    BzlLoad {
        label: Label,
        key: String,
        key_class: &'static str,
        is_build_prelude: bool,
    },
    /// An owner keyed by a value, `SymbolGenerator.create(owner)` (Java: `owner.equals`).
    /// `class` names the Java class of the owner, so that keys of different classes stay
    /// unequal; `key` is the owner's identity within its class.
    // Java: net/starlark/java/eval/SymbolGenerator.java:51 SymbolGenerator.create
    Keyed { class: &'static str, key: String },
}

impl SymbolOwner {
    /// A keyed owner of Java class `class` whose identity is `key`.
    pub fn keyed(class: &'static str, key: impl Into<String>) -> SymbolOwner {
        SymbolOwner::Keyed {
            class,
            key: key.into(),
        }
    }
}

impl fmt::Display for SymbolOwner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // PORT: Java prints `Object.toString()` (class name and identity hash), which has no
            // stable counterpart; Blaze prints the transient owner's id.
            SymbolOwner::Transient(id) => write!(f, "transient-{id}"),
            SymbolOwner::Label(label) | SymbolOwner::BzlLoad { label, .. } => {
                write!(f, "{}", label.get_canonical_form())
            }
            SymbolOwner::Keyed { key, .. } => f.write_str(key),
        }
    }
}

/// Makes the identity tokens of one owner: each [`SymbolGenerator::generate`] gives the owner
/// with the next index.
// Java: net/starlark/java/eval/SymbolGenerator.java:37 SymbolGenerator
#[derive(Debug)]
pub struct SymbolGenerator<T> {
    owner: T,
    index: AtomicU64,
}

/// Java `SymbolGenerator.CONSTANT_SYMBOL`: a token for values whose identity never matters.
// Java: net/starlark/java/eval/SymbolGenerator.java:39 SymbolGenerator.CONSTANT_SYMBOL
pub static CONSTANT_SYMBOL: OnceLock<Symbol<SymbolOwner>> = OnceLock::new();

/// [`CONSTANT_SYMBOL`], made on first use.
pub fn constant_symbol() -> &'static Symbol<SymbolOwner> {
    CONSTANT_SYMBOL.get_or_init(|| SymbolGenerator::create_transient().generate())
}

impl<T> SymbolGenerator<T> {
    // Java: net/starlark/java/eval/SymbolGenerator.java:51 SymbolGenerator.create
    pub fn create(owner: T) -> SymbolGenerator<T> {
        SymbolGenerator {
            owner,
            index: AtomicU64::new(0),
        }
    }

    // Java: net/starlark/java/eval/SymbolGenerator.java:84 SymbolGenerator.getOwner
    pub fn get_owner(&self) -> &T {
        &self.owner
    }
}

impl SymbolGenerator<SymbolOwner> {
    // Java: net/starlark/java/eval/SymbolGenerator.java:72 SymbolGenerator.createTransient
    pub fn create_transient() -> SymbolGenerator<SymbolOwner> {
        SymbolGenerator::create(SymbolOwner::Transient(
            NEXT_TRANSIENT_OWNER.fetch_add(1, Ordering::Relaxed),
        ))
    }
}

impl<T: Clone> SymbolGenerator<T> {
    /// The owner with the next index (Java's method is `synchronized`; the index is atomic).
    // Java: net/starlark/java/eval/SymbolGenerator.java:80 SymbolGenerator.generate
    pub fn generate(&self) -> Symbol<T> {
        Symbol::Local(LocalSymbol::new(
            self.owner.clone(),
            self.index.fetch_add(1, Ordering::Relaxed),
        ))
    }
}

/// An identity token: local (owner and index) or exported (owner and name).
// Java: net/starlark/java/eval/SymbolGenerator.java:91 SymbolGenerator.Symbol
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Symbol<T> {
    Local(LocalSymbol<T>),
    Global(GlobalSymbol<T>),
}

impl<T: Clone> Symbol<T> {
    /// A global symbol of this symbol's owner, named `name`.
    // Java: net/starlark/java/eval/SymbolGenerator.java:98 SymbolGenerator.Symbol.exportAs
    pub fn export_as(&self, name: &str) -> Symbol<T> {
        Symbol::Global(GlobalSymbol::create(self.get_owner().clone(), name))
    }
}

impl<T> Symbol<T> {
    // Java: net/starlark/java/eval/SymbolGenerator.java:102 SymbolGenerator.Symbol.getOwner
    pub fn get_owner(&self) -> &T {
        match self {
            Symbol::Local(s) => s.get_owner(),
            Symbol::Global(s) => s.get_owner(),
        }
    }

    // Java: net/starlark/java/eval/SymbolGenerator.java:104 SymbolGenerator.Symbol.isGlobal
    pub fn is_global(&self) -> bool {
        match self {
            // Java: net/starlark/java/eval/SymbolGenerator.java:127 SymbolGenerator.LocalSymbol.isGlobal
            Symbol::Local(_) => false,
            // Java: net/starlark/java/eval/SymbolGenerator.java:176 SymbolGenerator.GlobalSymbol.isGlobal
            Symbol::Global(_) => true,
        }
    }

    /// The index of a local symbol (`None` for a global one).
    pub fn local_index(&self) -> Option<u64> {
        match self {
            Symbol::Local(s) => Some(s.index),
            Symbol::Global(_) => None,
        }
    }
}

impl<T: fmt::Display> fmt::Display for Symbol<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Symbol::Local(s) => s.fmt(f),
            Symbol::Global(s) => s.fmt(f),
        }
    }
}

/// A symbol of an owner and an index.
// Java: net/starlark/java/eval/SymbolGenerator.java:107 SymbolGenerator.LocalSymbol
#[derive(Debug, Clone)]
pub struct LocalSymbol<T> {
    owner: T,
    index: u64,
    /// The memoized hash code (Java `lazyHashCode`; Java takes `0` as "not computed yet" and
    /// computes again for a code of `0`, the cell computes once).
    lazy_hash_code: OnceLock<u64>,
}

impl<T> LocalSymbol<T> {
    // Java: net/starlark/java/eval/SymbolGenerator.java:113 SymbolGenerator.LocalSymbol.<init>
    fn new(owner: T, index: u64) -> LocalSymbol<T> {
        // Java's null-owner check has no counterpart: the owner is never null here.
        LocalSymbol {
            owner,
            index,
            lazy_hash_code: OnceLock::new(),
        }
    }

    // Java: net/starlark/java/eval/SymbolGenerator.java:122 SymbolGenerator.LocalSymbol.getOwner
    pub fn get_owner(&self) -> &T {
        &self.owner
    }

    pub fn index(&self) -> u64 {
        self.index
    }
}

// Java: net/starlark/java/eval/SymbolGenerator.java:132 SymbolGenerator.LocalSymbol.toString
impl<T: fmt::Display> fmt::Display for LocalSymbol<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "LocalSymbol{{owner={}, index={}}}",
            self.owner, self.index
        )
    }
}

// Java: net/starlark/java/eval/SymbolGenerator.java:137 SymbolGenerator.LocalSymbol.equals
impl<T: PartialEq> PartialEq for LocalSymbol<T> {
    fn eq(&self, that: &LocalSymbol<T>) -> bool {
        std::ptr::eq(self, that) || (self.owner == that.owner && self.index == that.index)
    }
}

impl<T: Eq> Eq for LocalSymbol<T> {}

// Java: net/starlark/java/eval/SymbolGenerator.java:148 SymbolGenerator.LocalSymbol.hashCode
impl<T: Hash> Hash for LocalSymbol<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let code = *self.lazy_hash_code.get_or_init(|| {
            // PORT: Java mixes `owner.hashCode()`; the owner's `Hash` stands in for it.
            let mut owner_hasher = DefaultHasher::new();
            self.owner.hash(&mut owner_hasher);
            let mut hash_code: u64 = 1000003;
            hash_code ^= owner_hasher.finish();
            hash_code = hash_code.wrapping_mul(1000003);
            hash_code ^= self.index;
            hash_code
        });
        state.write_u64(code);
    }
}

/// A symbol of an owner and the name of a global variable.
// Java: net/starlark/java/eval/SymbolGenerator.java:168 SymbolGenerator.GlobalSymbol
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GlobalSymbol<T> {
    owner: T,
    name: String,
}

impl<T> GlobalSymbol<T> {
    // Java: net/starlark/java/eval/SymbolGenerator.java:169 SymbolGenerator.GlobalSymbol.create
    fn create(owner: T, name: &str) -> GlobalSymbol<T> {
        GlobalSymbol {
            owner,
            name: name.to_owned(),
        }
    }

    pub fn get_owner(&self) -> &T {
        &self.owner
    }

    // Java: net/starlark/java/eval/SymbolGenerator.java:173 SymbolGenerator.GlobalSymbol.getName
    pub fn get_name(&self) -> &str {
        &self.name
    }
}

/// The AutoValue `toString` of `GlobalSymbol`.
impl<T: fmt::Display> fmt::Display for GlobalSymbol<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "GlobalSymbol{{owner={}, name={}}}",
            self.owner, self.name
        )
    }
}
