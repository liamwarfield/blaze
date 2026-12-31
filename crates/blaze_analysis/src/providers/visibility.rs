//! Ports of `analysis/VisibilityProvider.java` and `analysis/VisibilityProviderImpl.java`.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, LazyLock};

use blaze_collect::{NestedSet, NestedSetBuilder, Order};
use blaze_packages::target::{PackageGroupContents, PackageSpecification};
use blaze_util::compact::SmallArc;
use parking_lot::RwLock;

use crate::provider_map::TransitiveInfoProvider;

/// A `PackageGroupContents` as a NestedSet element (shared, compared by value).
///
/// PORT: `blaze_packages::PackageGroupContents` has value equality but no `Hash`; its string form
/// is a function of the value, so hashing it is consistent with equality.
#[derive(Clone)]
pub struct PackageGroupContentsRef(pub Arc<PackageGroupContents>);

impl PackageGroupContentsRef {
    pub fn new(contents: PackageGroupContents) -> PackageGroupContentsRef {
        PackageGroupContentsRef(Arc::new(contents))
    }

    pub fn get(&self) -> &PackageGroupContents {
        &self.0
    }
}

impl PartialEq for PackageGroupContentsRef {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || *self.0 == *other.0
    }
}

impl Eq for PackageGroupContentsRef {}

impl Hash for PackageGroupContentsRef {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.to_string().hash(state);
    }
}

impl fmt::Debug for PackageGroupContentsRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl fmt::Display for PackageGroupContentsRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A target's visibility (Java `NestedSet<PackageGroupContents>`).
pub type Visibility = NestedSet<PackageGroupContentsRef>;

/// The data of a target's visibility (Java `VisibilityProvider.getVisibility()`), as stored in
/// `ConfiguredTargetBase`.
#[derive(Clone)]
pub struct VisibilityProviderData {
    pub visibility: Visibility,
}

impl VisibilityProviderData {
    /// The data of `visibility`, shared by the targets that have that set.
    // PORT: no Java counterpart (performance): in Java the target has the set itself.
    pub fn shared(visibility: Visibility) -> SmallArc<VisibilityProviderData> {
        static LAST: [LastShared<VisibilityProviderData>; PLACES] =
            [const { RwLock::new(None) }; PLACES];
        shared(&LAST, visibility, 0, |visibility| {
            VisibilityProviderData::new(visibility)
        })
    }

    pub fn new(visibility: Visibility) -> VisibilityProviderData {
        VisibilityProviderData { visibility }
    }
}

impl fmt::Debug for VisibilityProviderData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.visibility)
    }
}

// Java: com/google/devtools/build/lib/analysis/VisibilityProvider.java:41 VisibilityProvider.PUBLIC_VISIBILITY
static PUBLIC_VISIBILITY: LazyLock<Visibility> = LazyLock::new(|| {
    NestedSetBuilder::create(
        Order::STABLE_ORDER,
        [PackageGroupContentsRef::new(PackageGroupContents::create(
            &[PackageSpecification::everything()],
        ))],
    )
});

// Java: com/google/devtools/build/lib/analysis/VisibilityProvider.java:46 VisibilityProvider.PRIVATE_VISIBILITY
static PRIVATE_VISIBILITY: LazyLock<Visibility> =
    LazyLock::new(|| NestedSetBuilder::empty_set(Order::STABLE_ORDER));

/// Java `VisibilityProvider.PUBLIC_VISIBILITY`.
pub fn public_visibility() -> Visibility {
    PUBLIC_VISIBILITY.clone()
}

/// Java `VisibilityProvider.PRIVATE_VISIBILITY`.
pub fn private_visibility() -> Visibility {
    PRIVATE_VISIBILITY.clone()
}

const PLACES: usize = 64;

/// The object last made for one of the sets, or `variant`s of a set, that have this place.
type LastShared<T> = RwLock<Option<(Visibility, u8, SmallArc<T>)>>;

/// The object of `visibility` that `places` has, else a new one, which takes its place. Most
/// targets have the public or the private set, or that of the target before them.
fn shared<T>(
    places: &'static [LastShared<T>; PLACES],
    visibility: Visibility,
    variant: u8,
    make: impl FnOnce(Visibility) -> T,
) -> SmallArc<T> {
    let place = &places[(visibility.identity() as usize ^ usize::from(variant) << 5) % PLACES];
    if let Some((set, of_variant, object)) = &*place.read()
        && *of_variant == variant
        && *set == visibility
    {
        return object.clone();
    }
    let object = SmallArc::new(make(visibility.clone()));
    // The object that was here is dropped after the lock.
    let _old = place.write().replace((visibility, variant, object.clone()));
    object
}

/// Provider class for configured targets that have a visibility.
// Java: com/google/devtools/build/lib/analysis/VisibilityProvider.java:30 VisibilityProvider
// Java: com/google/devtools/build/lib/analysis/VisibilityProviderImpl.java:24 VisibilityProviderImpl
// PORT: Java's interface (implemented by every AbstractConfiguredTarget) and its standalone
// implementation are one struct; `crate::configuredtargets::get_visibility_provider` returns it
// for any configured target.
#[derive(Clone, Debug)]
pub struct VisibilityProvider {
    visibility: Visibility,
    is_created_in_symbolic_macro: bool,
}

impl VisibilityProvider {
    // Java: com/google/devtools/build/lib/analysis/VisibilityProviderImpl.java:28 VisibilityProviderImpl.<init>
    pub fn new(visibility: Visibility, is_created_in_symbolic_macro: bool) -> VisibilityProvider {
        VisibilityProvider {
            visibility,
            is_created_in_symbolic_macro,
        }
    }

    /// The provider of a target of its own class, shared by the targets it is the same for.
    // PORT: no Java counterpart (performance): in Java the target is its provider.
    pub fn shared(
        visibility: Visibility,
        is_created_in_symbolic_macro: bool,
    ) -> SmallArc<VisibilityProvider> {
        static LAST: [LastShared<VisibilityProvider>; PLACES] =
            [const { RwLock::new(None) }; PLACES];
        shared(
            &LAST,
            visibility,
            u8::from(is_created_in_symbolic_macro),
            |visibility| VisibilityProvider::new(visibility, is_created_in_symbolic_macro),
        )
    }

    /// Returns the visibility specification, as determined by the `visibility` attribute and the
    /// package-level default visibility.
    // Java: com/google/devtools/build/lib/analysis/VisibilityProvider.java:64 VisibilityProvider.getVisibility
    // Java: com/google/devtools/build/lib/analysis/VisibilityProviderImpl.java:38 VisibilityProviderImpl.getVisibility
    pub fn get_visibility(&self) -> &Visibility {
        &self.visibility
    }

    /// Returns whether this target was instantiated in a symbolic macro.
    // Java: com/google/devtools/build/lib/analysis/VisibilityProvider.java:75 VisibilityProvider.isCreatedInSymbolicMacro
    // Java: com/google/devtools/build/lib/analysis/VisibilityProviderImpl.java:43 VisibilityProviderImpl.isCreatedInSymbolicMacro
    pub fn is_created_in_symbolic_macro(&self) -> bool {
        self.is_created_in_symbolic_macro
    }
}

impl TransitiveInfoProvider for VisibilityProvider {
    fn java_class_name(&self) -> &'static str {
        "VisibilityProvider"
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_and_private_visibility() {
        assert_eq!(public_visibility().to_list().len(), 1);
        assert!(private_visibility().is_empty());
        // Java constants are singletons.
        assert!(public_visibility() == public_visibility());
    }

    #[test]
    fn targets_share_the_objects_of_a_visibility() {
        for in_macro in [false, true] {
            let a = VisibilityProvider::shared(public_visibility(), in_macro);
            assert!(a.get_visibility() == &public_visibility());
            assert_eq!(a.is_created_in_symbolic_macro(), in_macro);
        }
        let set = || {
            NestedSetBuilder::create(
                Order::STABLE_ORDER,
                [PackageGroupContentsRef::new(PackageGroupContents::create(
                    &[],
                ))],
            )
        };
        for set in (0..3 * PLACES).map(|_| set()) {
            let provider = VisibilityProvider::shared(set.clone(), false);
            assert!(provider.get_visibility() == &set);
            assert!(VisibilityProviderData::shared(set.clone()).visibility == set);
        }
    }
}
