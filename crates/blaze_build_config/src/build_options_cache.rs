//! Port of `analysis/config/BuildOptionsCache.java`.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;

use blaze_events::EventHandler;
use parking_lot::Mutex;

use crate::build_options::{BuildOptions, BuildOptionsView};

/// The transition a [`BuildOptionsCache`] applies: `(fromOptions, context, eventHandler)` to the
/// new options.
///
/// PORT: Java's `CacheRetrievalFunction.apply` may throw `InterruptedException`; the only
/// function at the pin (TestTrimmingLogic.CACHE) cannot, and its caller turns one into an
/// `IllegalStateException`, so the Rust function does not return an error.
// Java: com/google/devtools/build/lib/analysis/config/BuildOptionsCache.java:48 BuildOptionsCache.CacheRetrievalFunction
pub type CacheRetrievalFunction<T> =
    Box<dyn Fn(&BuildOptionsView<'_>, &T, Option<&dyn EventHandler>) -> BuildOptions + Send + Sync>;

/// Protects against excessive memory consumption when the same transition applies multiple
/// times.
///
/// For example: an exec transition to `//my:exec_platform` for a tool that every rule in the
/// target configuration depends on.
///
/// Specifically, if `(origOptions1, context1)` produces `toOptions1`, `(origOptions2, context2)`
/// produces `toOptions2`, `origOptions1.equals(origOptions2)`, and `context1.equals(context2)`,
/// this guarantees that `toOptions1 == toOptions2` (the same `Arc`).
///
/// This means applying the same transition to the same source multiple times always returns the
/// same reference.
///
/// PORT: Java holds the `BuildOptions` softly (`Caffeine.softValues()`): the JVM may clear them
/// under memory pressure, after which the next request computes them again. Rust has no soft
/// references, so the values are held for the life of the cache. The only cache at the pin is
/// the static `TestTrimmingLogic.CACHE` (transitions.rs), which lives as long as the server
/// process; its size is bounded by the number of distinct `(checksum, context)` pairs the server
/// is asked for (one entry per distinct source configuration, the context being always `true`).
/// This is a memory difference only: a cleared Java entry is recomputed to an equal value, so
/// every result is the same.
// Java: com/google/devtools/build/lib/analysis/config/BuildOptionsCache.java:41 BuildOptionsCache
pub struct BuildOptionsCache<T: Eq + Hash + Clone> {
    cache: Mutex<HashMap<CacheKey<T>, Arc<BuildOptions>>>,
    transition: CacheRetrievalFunction<T>,
}

impl<T: Eq + Hash + Clone> BuildOptionsCache<T> {
    // Java: com/google/devtools/build/lib/analysis/config/BuildOptionsCache.java:55 BuildOptionsCache.<init>
    pub fn new(transition: CacheRetrievalFunction<T>) -> BuildOptionsCache<T> {
        BuildOptionsCache {
            cache: Mutex::new(HashMap::new()),
            transition,
        }
    }

    /// Applies the given transition to the given `(from_options, context)` pair. Returns an
    /// existing `BuildOptions` instance if one is already associated with that key. Else
    /// constructs and caches a new `BuildOptions` instance using the given transition function.
    ///
    /// PORT: Caffeine's `Cache.get` runs the function at most once per key at a time, holding
    /// the key's entry; here the function runs outside the lock and, when two callers race, the
    /// first value stored is the one both get (so the same reference is still returned).
    // Java: com/google/devtools/build/lib/analysis/config/BuildOptionsCache.java:68 BuildOptionsCache.applyTransition
    pub fn apply_transition(
        &self,
        from_options: &BuildOptionsView<'_>,
        context: T,
        event_handler: Option<&dyn EventHandler>,
    ) -> Arc<BuildOptions> {
        let key = CacheKey::create(from_options.underlying().checksum().to_owned(), context);
        if let Some(cached) = self.cache.lock().get(&key) {
            return cached.clone();
        }
        let computed = Arc::new((self.transition)(from_options, &key.context, event_handler));
        self.cache.lock().entry(key).or_insert(computed).clone()
    }
}

/// Helper class for matching (`BuildOptions`, `T`) cache keys by `BuildOptions::checksum`.
// Java: com/google/devtools/build/lib/analysis/config/BuildOptionsCache.java:94 BuildOptionsCache.CacheKey
#[derive(Clone, PartialEq, Eq, Hash)]
struct CacheKey<T> {
    checksum: String,
    context: T,
}

impl<T> CacheKey<T> {
    // Java: com/google/devtools/build/lib/analysis/config/BuildOptionsCache.java:100 BuildOptionsCache.CacheKey.create
    fn create(checksum: String, context: T) -> CacheKey<T> {
        CacheKey { checksum, context }
    }
}
