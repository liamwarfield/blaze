//! Ports of SymbolGeneratorTest.

// Java: net/starlark/java/eval/SymbolGeneratorTest.java:25 SymbolGeneratorTest

use std::cell::Cell;
use std::hash::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;
use std::rc::Rc;

use blaze_starlark::symbol_generator::Symbol;
use blaze_starlark::symbol_generator::SymbolGenerator;

/// Java's `new Object()` owners: equal only to themselves (each test object gets its own id).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Obj(u32);

/// Java `Object.hashCode()` of a symbol.
fn hash_code<T: Hash>(symbol: &Symbol<T>) -> u64 {
    let mut hasher = DefaultHasher::new();
    symbol.hash(&mut hasher);
    hasher.finish()
}

/// Guava's `EqualsTester.testEquals`: the members of a group are equal to each other and hash
/// alike; members of different groups are unequal.
fn test_equals<T: PartialEq + Hash + std::fmt::Debug>(groups: &[&[&Symbol<T>]]) {
    for (gi, group) in groups.iter().enumerate() {
        for a in group.iter() {
            for b in group.iter() {
                assert_eq!(a, b, "group {gi}: members must be equal");
                assert_eq!(
                    hash_code(a),
                    hash_code(b),
                    "group {gi}: hash codes must match"
                );
            }
        }
        for (hi, other) in groups.iter().enumerate() {
            if hi == gi {
                continue;
            }
            for a in group.iter() {
                for b in other.iter() {
                    assert_ne!(a, b, "group {gi} and group {hi} must be unequal");
                }
            }
        }
    }
}

// Java: net/starlark/java/eval/SymbolGeneratorTest.java:28 SymbolGeneratorTest.localSymbol_equalityAndHashCode
// Not ported: a `java-ignored` row of docs/not-ported.md (added 2026-12-23, 00:57). Java does not
// run the class at the pin (the EvalTests suite, EvalTests.java:20-38, does not list it), and run,
// the method fails: it puts s1a and s1aPrime (two generators of one owner, index 0 each) in
// separate EqualsTester groups (:47) and asserts them unequal (:55), while LocalSymbol.equals
// (SymbolGenerator.java:137-144) makes them equal; on the oracle's JDK with Bazel's jar
// `s1a.equals(s1aPrime)` is true (~/.cache/blaze/work/debugger-fix/sd1/symcheck.txt). The body:
//
//     Object owner1 = new Object();
//     Object owner2 = new Object();
//     generator1 = create(owner1); generator2 = create(owner2);
//     s1a = generator1.generate(); s1b = generator1.generate(); s2a = generator2.generate();
//     generator1Prime = create(owner1); s1aPrime = generator1Prime.generate();
//     EqualsTester groups: (s1a, s1a), (s1b), (s2a), (s1aPrime);
//     s1a != s1b; s1a != s2a; s1b != s2a; s1a != s1aPrime.

/// The assertions of SymbolGeneratorTest.java:28 that Java's code satisfies, with s1aPrime in the
/// group of s1a.
///
/// PORT: Java's own test expects s1a != s1aPrime; `equals` (SymbolGenerator.java:137-144) and the
/// JVM (sd1/symcheck.txt: true) say equal, and the port follows `equals`.
#[test]
fn blaze_only_local_symbol_equality_and_hash_code() {
    let owner1 = Obj(1);
    let owner2 = Obj(2);

    let generator1 = SymbolGenerator::create(owner1.clone());
    let generator2 = SymbolGenerator::create(owner2);

    let s1a = generator1.generate(); // owner1, index 0
    let s1b = generator1.generate(); // owner1, index 1
    let s2a = generator2.generate(); // owner2, index 0

    // Another generator with the same owner object
    let generator1_prime = SymbolGenerator::create(owner1);
    let s1a_prime = generator1_prime.generate(); // owner1, index 0

    test_equals(&[&[&s1a, &s1a, &s1a_prime], &[&s1b], &[&s2a]]);

    assert_ne!(s1a, s1b);
    assert_ne!(s1a, s2a);
    assert_ne!(s1b, s2a);

    // Same owner and index: equal by LocalSymbol.equals.
    assert_eq!(s1a, s1a_prime);
}

// Java: net/starlark/java/eval/SymbolGeneratorTest.java:59 SymbolGeneratorTest.localSymbol_hashCode_isMemoized
#[test]
fn local_symbol_hash_code_is_memoized() {
    // Java: SymbolGeneratorTest.java:60 HashCounter (a local class)
    #[derive(Debug)]
    struct HashCounter {
        hash_code_calls: Cell<i32>,
        hash: i32,
    }

    impl HashCounter {
        fn new(hash: i32) -> HashCounter {
            HashCounter {
                hash_code_calls: Cell::new(0),
                hash,
            }
        }
    }

    impl Hash for HashCounter {
        fn hash<H: Hasher>(&self, state: &mut H) {
            self.hash_code_calls.set(self.hash_code_calls.get() + 1);
            self.hash.hash(state);
        }
    }

    // `Rc`: the symbol holds the same owner object as the test, as Java's reference does.
    let owner = Rc::new(HashCounter::new(123));
    let generator = SymbolGenerator::create(owner.clone());
    let symbol = generator.generate();

    let hash1 = hash_code(&symbol);
    assert_eq!(owner.hash_code_calls.get(), 1);

    let hash2 = hash_code(&symbol);
    assert_eq!(hash1, hash2);
    assert_eq!(owner.hash_code_calls.get(), 1); // Should not have incremented

    let hash3 = hash_code(&symbol);
    assert_eq!(hash1, hash3);
    assert_eq!(owner.hash_code_calls.get(), 1); // Should still be 1
}

// Java: net/starlark/java/eval/SymbolGeneratorTest.java:92 SymbolGeneratorTest.globalSymbol_equalityAndHashCode
#[test]
fn global_symbol_equality_and_hash_code() {
    let owner1 = Obj(1);
    let owner2 = Obj(2);

    let generator1 = SymbolGenerator::create(owner1);
    let generator2 = SymbolGenerator::create(owner2);

    let local1 = generator1.generate();
    let local2 = generator2.generate();

    let g1a = local1.export_as("name1");
    let g1a_dup = local1.export_as("name1");
    let g1b = local1.export_as("name2");
    let g2a = local2.export_as("name1");

    test_equals(&[&[&g1a, &g1a_dup], &[&g1b], &[&g2a]]);
}

// Blaze-only: the owners `ThreadContext` gives its tokens. They rest on StarlarkThread.java:477
// (`createTransient`: a thread without a named owner gets `SymbolGenerator.createTransient()`),
// SymbolGenerator.java:72-73 (a fresh owner object per transient generator) and :137-144 (tokens
// are equal when owner and index are).

fn context() -> blaze_starlark::ThreadContext {
    blaze_starlark::ThreadContext::new(
        blaze_starlark::Phase::Other,
        std::sync::Arc::new(blaze_starlark::StarlarkSemantics::default()),
        std::sync::Arc::new(blaze_starlark::thread::CollectingEvents::default()),
    )
}

#[test]
fn blaze_only_transient_thread_tokens_differ_across_threads() {
    let first = context();
    let second = context();
    let a = first.next_identity_token();
    let b = second.next_identity_token();
    assert_eq!(a.local_index(), Some(0));
    assert_eq!(b.local_index(), Some(0));
    assert_ne!(a, b);
    assert_ne!(first.next_identity_token(), a);
}

#[test]
fn blaze_only_keyed_thread_tokens_agree_across_threads() {
    use blaze_starlark::symbol_generator::SymbolOwner;
    let first = context().with_symbol_owner(SymbolOwner::keyed("String", "k"));
    let second = context().with_symbol_owner(SymbolOwner::keyed("String", "k"));
    let other = context().with_symbol_owner(SymbolOwner::keyed("String", "j"));
    let a = first.next_identity_token();
    assert_eq!(a, second.next_identity_token());
    assert_ne!(a, other.next_identity_token());
    assert_ne!(a, first.next_identity_token());
}
