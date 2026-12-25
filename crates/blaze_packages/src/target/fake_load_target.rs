//! Port of `query2/compat/FakeLoadTarget.java`: a fake target so that query can report loaded
//! .bzl files as targets.
// PORT: move to blaze_query (query2/compat) if the Target enum ever opens up; it is a Target
// variant, so it lives with the targets.

use std::fmt;

use blaze_cmdline::Label;
use blaze_starlark::Location;
use blaze_util::compact::SmallArc;

use crate::package::PackageDeclarations;
use crate::package::PackageMetadata;
use crate::package::RuleVisibility;
use crate::target::TargetData;

/// A fake target for a loaded .bzl file (Java `FakeLoadTarget`).
// Java: com/google/devtools/build/lib/query2/compat/FakeLoadTarget.java:32 FakeLoadTarget
#[derive(Debug, Clone)]
pub struct FakeLoadTarget {
    label: Label,
    /// Java `pkg.getMetadata()` of the package owning the BUILD file.
    package_metadata: SmallArc<PackageMetadata>,
    /// Java `pkg.getDeclarations()`.
    package_declarations: SmallArc<PackageDeclarations>,
    /// Java `pkg`: the packageoid owning the BUILD file.
    pkg: crate::package::Packageoid,
}

impl FakeLoadTarget {
    /// `packageoid_of_build_file`: the packageoid owning the package's BUILD file, a monolithic
    /// package or the top-level package piece.
    // Java: com/google/devtools/build/lib/query2/compat/FakeLoadTarget.java:42 FakeLoadTarget.<init>
    pub fn new(label: Label, packageoid_of_build_file: crate::package::Packageoid) -> Self {
        use crate::package::Packageoid;
        blaze_util::check_argument!(
            match &packageoid_of_build_file {
                Packageoid::Package(pkg) => pkg
                    .get_build_file()
                    .packageoid_cell()
                    .get(pkg.get_build_file_label())
                    .ptr_eq(&packageoid_of_build_file),
                Packageoid::PackagePiece(piece) => matches!(
                    piece.get_identifier(),
                    crate::package::package_piece::PackagePieceIdentifier::ForBuildFile(_)
                ),
            },
            "{:?} must be either a monolithic package or a top-level package piece",
            packageoid_of_build_file
        );
        FakeLoadTarget {
            label,
            package_metadata: packageoid_of_build_file.get_metadata().clone().into(),
            package_declarations: packageoid_of_build_file.get_declarations().clone().into(),
            pkg: packageoid_of_build_file,
        }
    }

    // Java: com/google/devtools/build/lib/query2/compat/FakeLoadTarget.java:59 FakeLoadTarget.getPackageoid
    pub fn get_packageoid(&self) -> &crate::package::Packageoid {
        &self.pkg
    }

    pub fn get_label(&self) -> &Label {
        &self.label
    }

    // Java: com/google/devtools/build/lib/query2/compat/FakeLoadTarget.java:64 FakeLoadTarget.getPackageMetadata
    pub fn get_package_metadata(&self) -> &SmallArc<PackageMetadata> {
        &self.package_metadata
    }

    // Java: com/google/devtools/build/lib/query2/compat/FakeLoadTarget.java:69 FakeLoadTarget.getPackageDeclarations
    pub fn get_package_declarations(&self) -> &SmallArc<PackageDeclarations> {
        &self.package_declarations
    }

    // Java: com/google/devtools/build/lib/query2/compat/FakeLoadTarget.java:94 FakeLoadTarget.getRawVisibility
    pub fn get_raw_visibility(&self) -> Option<RuleVisibility> {
        Some(RuleVisibility::Public)
    }

    // Java: com/google/devtools/build/lib/query2/compat/FakeLoadTarget.java:99 FakeLoadTarget.isConfigurable
    pub fn is_configurable(&self) -> bool {
        true
    }

    /// Java `FakeLoadTarget.targetKind()`: `"source file"`.
    // Java: com/google/devtools/build/lib/query2/compat/FakeLoadTarget.java:122 FakeLoadTarget.targetKind
    pub fn target_kind() -> &'static str {
        "source file"
    }
}

impl PartialEq for FakeLoadTarget {
    // Java: com/google/devtools/build/lib/query2/compat/FakeLoadTarget.java:114 FakeLoadTarget.equals
    fn eq(&self, other: &FakeLoadTarget) -> bool {
        self.label == other.label && self.pkg.ptr_eq(&other.pkg)
    }
}

impl fmt::Display for FakeLoadTarget {
    // Java: com/google/devtools/build/lib/query2/compat/FakeLoadTarget.java:104 FakeLoadTarget.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.label)
    }
}

impl TargetData for FakeLoadTarget {
    // Java: com/google/devtools/build/lib/query2/compat/FakeLoadTarget.java:74 FakeLoadTarget.getTargetKind
    fn get_target_kind(&self) -> String {
        FakeLoadTarget::target_kind().to_owned()
    }

    // Java: com/google/devtools/build/lib/query2/compat/FakeLoadTarget.java:89 FakeLoadTarget.getLocation
    fn get_location(&self) -> Location {
        self.package_metadata.get_build_file_location()
    }

    fn get_label(&self) -> &Label {
        &self.label
    }
}
