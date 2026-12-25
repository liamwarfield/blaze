//! `Target.getPackageoid()`: the package or package piece a target belongs to (Java
//! `packages/Packageoid.java`, as far as `getTargets()`).
//!
//! PORT: Java's targets hold their packageoid (`pkg`, set at construction). Blaze's targets do
//! not own their package (no `Arc` cycle, crates/blaze_packages/DESIGN.md "Targets"): each
//! holds a [`PackageoidCell`], a weak reference set once, when the package or piece that
//! collects the target is built (`TargetDefinitionContext::finish_build`,
//! `finish_build_piece`). A target created in a piece keeps the piece, as Java's `pkg` does.

use std::fmt;
use std::sync::Arc;
use std::sync::Weak;

use blaze_util::compact::CompactArc;
use blaze_util::compact::CompactOnce;

use crate::package::Package;
use crate::package::PackagePiece;
use crate::package::SortedTargetMap;

/// Java `Packageoid.PACKAGE_OVERHEAD_UNSET`.
// Java: com/google/devtools/build/lib/packages/Packageoid.java:43 Packageoid.PACKAGE_OVERHEAD_UNSET
pub const PACKAGE_OVERHEAD_UNSET: i64 = -1;

/// The package or package piece of a target (Java `Packageoid`, whose subclasses are `Package`
/// and `PackagePiece`).
// Java: com/google/devtools/build/lib/packages/Packageoid.java:41 Packageoid
#[derive(Clone)]
pub enum Packageoid {
    Package(Arc<Package>),
    PackagePiece(Arc<PackagePiece>),
}

impl Packageoid {
    /// The targets of this packageoid, by name.
    // Java: com/google/devtools/build/lib/packages/Packageoid.java:132 Packageoid.getTargets
    pub fn get_targets(&self) -> &SortedTargetMap {
        match self {
            Packageoid::Package(pkg) => pkg.get_targets(),
            Packageoid::PackagePiece(piece) => piece.get_targets(),
        }
    }

    // Java: com/google/devtools/build/lib/packages/Packageoid.java Packageoid.getMetadata
    pub fn get_metadata(&self) -> &Arc<crate::package::PackageMetadata> {
        match self {
            Packageoid::Package(pkg) => pkg.get_metadata(),
            Packageoid::PackagePiece(piece) => piece.get_metadata(),
        }
    }

    // Java: com/google/devtools/build/lib/packages/Packageoid.java Packageoid.getDeclarations
    pub fn get_declarations(&self) -> &Arc<crate::package::PackageDeclarations> {
        match self {
            Packageoid::Package(pkg) => pkg.get_declarations(),
            Packageoid::PackagePiece(piece) => piece.get_declarations(),
        }
    }

    // Java: com/google/devtools/build/lib/packages/Packageoid.java:181 Packageoid.getPackageOverhead
    pub fn get_package_overhead(&self) -> Option<i64> {
        match self {
            Packageoid::Package(pkg) => pkg.get_package_overhead(),
            Packageoid::PackagePiece(piece) => piece.get_package_overhead(),
        }
    }

    /// Java `==` of two packageoids.
    pub fn ptr_eq(&self, other: &Packageoid) -> bool {
        match (self, other) {
            (Packageoid::Package(a), Packageoid::Package(b)) => Arc::ptr_eq(a, b),
            (Packageoid::PackagePiece(a), Packageoid::PackagePiece(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl fmt::Debug for Packageoid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Packageoid::Package(pkg) => write!(f, "Package({pkg})"),
            Packageoid::PackagePiece(piece) => write!(f, "PackagePiece({piece})"),
        }
    }
}

/// The weak form of a [`Packageoid`], held by a target.
#[derive(Clone)]
pub(crate) enum WeakPackageoid {
    Package(Weak<Package>),
    PackagePiece(Weak<PackagePiece>),
}

/// A target's packageoid (Java's `pkg` field of `Rule`, `InputFile`, `PackageGroup`,
/// `EnvironmentGroup`), set once when its package or piece is built.
#[derive(Clone, Default)]
pub struct PackageoidCell(CompactOnce<CompactArc<WeakPackageoid>>);

impl PackageoidCell {
    /// Records the packageoid that collects the target; a target already recorded keeps its
    /// first one (the piece it was created in).
    pub(crate) fn set(&self, packageoid: &CompactArc<WeakPackageoid>) {
        let _ = self.0.set(packageoid.clone());
    }

    /// The packageoid. Panics for a target that no package or piece collected, or whose
    /// package was dropped while the target was held (Java's target keeps its package alive).
    pub(crate) fn get(&self, target: &dyn fmt::Display) -> Packageoid {
        let weak = self.0.get().unwrap_or_else(|| {
            panic!("IllegalStateException: {target} was not collected by a package or piece")
        });
        let packageoid = match &**weak {
            WeakPackageoid::Package(pkg) => pkg.upgrade().map(Packageoid::Package),
            WeakPackageoid::PackagePiece(piece) => piece.upgrade().map(Packageoid::PackagePiece),
        };
        packageoid.unwrap_or_else(|| {
            panic!("IllegalStateException: the package of {target} was dropped while it was held")
        })
    }
}

impl fmt::Debug for PackageoidCell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.get().is_some() {
            "PackageoidCell(set)"
        } else {
            "PackageoidCell(unset)"
        })
    }
}
