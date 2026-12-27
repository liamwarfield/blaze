//! Ports `packages/InputFile.java`, `VisibilityLicenseSpecifiedInputFile.java`,
//! `PrivateVisibilityInputFile.java` and the parts of `FileTarget.java` input files use.

use std::fmt;
use std::num::NonZeroU32;
use std::sync::Arc;

use blaze_cmdline::Label;
use blaze_starlark::Location;
use blaze_util::compact::CompactBox;
use blaze_util::compact::SmallArc;
use blaze_vfs::Path;
use blaze_vfs::PathFragment;

use crate::macros::MacroInstance;
use crate::package::PackageDeclarations;
use crate::package::PackageMetadata;
use crate::package::RuleVisibility;
use crate::target::TargetData;
use crate::types::License;

/// Compact location stored on [`InputFile`] and [`crate::target::Rule`]: omits the BUILD file
/// path string (99.9% of targets live in their package's `build_filename`) and boxes non-BUILD
/// file paths so the inline footprint is 8 bytes with zero heap allocation on the common path.
// PORT: no Java counterpart (performance, baab60e9)
#[derive(Debug, Clone)]
pub(crate) enum CompactLocation {
    BuildFile { line: u32, column: OneMore },
    Other(CompactBox<(Arc<str>, u32, u32)>),
}

const _: () = assert!(std::mem::size_of::<CompactLocation>() == 8);

/// A number, kept as the next one, which is not 0.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OneMore(NonZeroU32);

impl OneMore {
    fn new(n: usize) -> OneMore {
        OneMore(NonZeroU32::MIN.saturating_add(n as u32))
    }

    pub(crate) fn get(self) -> u32 {
        self.0.get() - 1
    }
}

impl CompactLocation {
    pub(crate) fn from_location(location: Location, package_metadata: &PackageMetadata) -> Self {
        let build_path = package_metadata.build_filename.as_path();
        if location.file == build_path.get_path_string() {
            CompactLocation::BuildFile {
                line: location.line as u32,
                column: OneMore::new(location.column),
            }
        } else {
            CompactLocation::Other(CompactBox::new((
                Arc::from(location.file),
                location.line as u32,
                location.column as u32,
            )))
        }
    }

    pub(crate) fn to_location(&self, package_metadata: &PackageMetadata) -> Location {
        match self {
            CompactLocation::BuildFile { line, column } => Location {
                file: package_metadata
                    .build_filename
                    .as_path()
                    .get_path_string()
                    .to_owned(),
                line: *line as usize,
                column: column.get() as usize,
            },
            CompactLocation::Other(other) => Location {
                file: other.0.to_string(),
                line: other.1 as usize,
                column: other.2 as usize,
            },
        }
    }

    pub(crate) fn to_event_location(
        &self,
        package_metadata: &PackageMetadata,
    ) -> blaze_events::Location {
        match self {
            CompactLocation::BuildFile { line, column } => {
                let path = package_metadata.build_filename.as_path();
                blaze_events::Location::new(
                    path.get_path_string(),
                    *line as i32,
                    column.get() as i32,
                )
            }
            CompactLocation::Other(other) => {
                blaze_events::Location::new(&other.0, other.1 as i32, other.2 as i32)
            }
        }
    }

    pub(crate) fn with_parts<R>(
        &self,
        package_metadata: &PackageMetadata,
        f: impl FnOnce(&str, usize, usize) -> R,
    ) -> R {
        match self {
            CompactLocation::BuildFile { line, column } => {
                let path = package_metadata.build_filename.as_path();
                f(
                    path.get_path_string(),
                    *line as usize,
                    column.get() as usize,
                )
            }
            CompactLocation::Other(other) => f(&other.0, other.1 as usize, other.2 as usize),
        }
    }
}

/// Payload of [`InputFileKind::VisibilityLicenseSpecified`], boxed so plain and private
/// [`InputFile`] instances do not carry ~80 bytes of inline visibility/license fields.
// PORT: no Java counterpart (performance, baab60e9)
#[derive(Debug, Clone, PartialEq)]
pub struct VisibilityLicenseData {
    pub visibility: Option<RuleVisibility>,
    pub license: Option<License>,
}

/// The Java subclass of an [`InputFile`].
#[derive(Debug, Clone, PartialEq)]
pub enum InputFileKind {
    /// Plain `InputFile`.
    Plain,
    /// Java `VisibilityLicenseSpecifiedInputFile` (from `exports_files`).
    // Java: com/google/devtools/build/lib/packages/VisibilityLicenseSpecifiedInputFile.java:24 VisibilityLicenseSpecifiedInputFile
    VisibilityLicenseSpecified(CompactBox<VisibilityLicenseData>),
    /// Java `PrivateVisibilityInputFile` (implicitly created inputs with
    /// `--incompatible_no_implicit_file_export`).
    // Java: com/google/devtools/build/lib/packages/PrivateVisibilityInputFile.java:21 PrivateVisibilityInputFile
    PrivateVisibility,
}

impl InputFileKind {
    pub fn visibility_license_specified(
        visibility: Option<RuleVisibility>,
        license: Option<License>,
    ) -> Self {
        InputFileKind::VisibilityLicenseSpecified(CompactBox::new(VisibilityLicenseData {
            visibility,
            license,
        }))
    }
}

/// A source file of a package (Java `InputFile`).
// Java: com/google/devtools/build/lib/packages/InputFile.java:42 InputFile
#[derive(Debug, Clone)]
pub struct InputFile {
    /// Java `InputFile.pkg` (`getPackageoid()`): see [`crate::package::PackageoidCell`].
    packageoid: crate::package::PackageoidCell,
    label: Label,
    package_metadata: SmallArc<PackageMetadata>,
    package_declarations: SmallArc<PackageDeclarations>,
    /// PORT: stored on the target (see Rule).
    declaring_macro: Option<SmallArc<MacroInstance>>,
    location: CompactLocation,
    /// `None` for [`InputFileKind::Plain`].
    kind: Option<SmallArc<InputFileKind>>,
}

const _: () = assert!(std::mem::size_of::<InputFile>() == 32);

impl InputFile {
    // Java: com/google/devtools/build/lib/packages/InputFile.java:47 InputFile.<init>
    pub fn new(
        package_metadata: impl Into<SmallArc<PackageMetadata>>,
        package_declarations: impl Into<SmallArc<PackageDeclarations>>,
        label: Label,
        location: Location,
        kind: InputFileKind,
    ) -> Self {
        let package_metadata = package_metadata.into();
        let compact_loc = CompactLocation::from_location(location, &package_metadata);
        Self::new_with_compact_location(
            package_metadata,
            package_declarations,
            label,
            compact_loc,
            kind,
        )
    }

    // PORT: no Java counterpart (performance, baab60e9)
    pub(crate) fn new_with_compact_location(
        package_metadata: impl Into<SmallArc<PackageMetadata>>,
        package_declarations: impl Into<SmallArc<PackageDeclarations>>,
        label: Label,
        location: CompactLocation,
        kind: InputFileKind,
    ) -> Self {
        InputFile {
            packageoid: crate::package::PackageoidCell::default(),
            label,
            package_metadata: package_metadata.into(),
            package_declarations: package_declarations.into(),
            declaring_macro: None,
            location,
            kind: match kind {
                InputFileKind::Plain => None,
                InputFileKind::PrivateVisibility => {
                    static PRIVATE: std::sync::LazyLock<SmallArc<InputFileKind>> =
                        std::sync::LazyLock::new(|| {
                            SmallArc::new(InputFileKind::PrivateVisibility)
                        });
                    Some(PRIVATE.clone())
                }
                specified => Some(SmallArc::new(specified)),
            },
        }
    }

    /// Records the innermost symbolic macro the file was declared in (Java: the package's
    /// `targetsToDeclaringMacro` entry).
    pub fn with_declaring_macro(mut self, declaring_macro: Option<Arc<MacroInstance>>) -> Self {
        self.declaring_macro = declaring_macro.map(SmallArc::from);
        self
    }

    pub fn kind(&self) -> &InputFileKind {
        self.kind.as_deref().unwrap_or(&InputFileKind::Plain)
    }

    pub fn get_label(&self) -> &Label {
        &self.label
    }

    pub fn get_name(&self) -> &str {
        self.label.get_name()
    }

    // Java: com/google/devtools/build/lib/packages/FileTarget.java:37 FileTarget.getFilename
    pub fn get_filename(&self) -> &str {
        self.label.get_name()
    }

    // Java: com/google/devtools/build/lib/packages/InputFile.java:63 InputFile.getPackageMetadata
    pub fn get_package_metadata(&self) -> &SmallArc<PackageMetadata> {
        &self.package_metadata
    }

    // Java: com/google/devtools/build/lib/packages/InputFile.java:68 InputFile.getPackageDeclarations
    pub fn get_package_declarations(&self) -> &SmallArc<PackageDeclarations> {
        &self.package_declarations
    }

    pub fn get_declaring_macro(&self) -> Option<&SmallArc<MacroInstance>> {
        self.declaring_macro.as_ref()
    }

    // Java: com/google/devtools/build/lib/packages/InputFile.java:72 InputFile.isVisibilitySpecified
    pub fn is_visibility_specified(&self) -> bool {
        match self.kind() {
            InputFileKind::Plain => false,
            // Java: com/google/devtools/build/lib/packages/VisibilityLicenseSpecifiedInputFile.java:41 VisibilityLicenseSpecifiedInputFile.isVisibilitySpecified
            InputFileKind::VisibilityLicenseSpecified(data) => data.visibility.is_some(),
            // Java: com/google/devtools/build/lib/packages/PrivateVisibilityInputFile.java:28 PrivateVisibilityInputFile.isVisibilitySpecified
            InputFileKind::PrivateVisibility => true,
        }
    }

    // Java: com/google/devtools/build/lib/packages/InputFile.java:77 InputFile.isBuildFile
    pub fn is_build_file(&self) -> bool {
        self.label == self.package_metadata.build_file_label
    }

    // Java: com/google/devtools/build/lib/packages/InputFile.java:83 InputFile.getRawVisibility
    pub fn get_raw_visibility(&self) -> Option<RuleVisibility> {
        match self.kind() {
            InputFileKind::Plain => None,
            // Java: com/google/devtools/build/lib/packages/VisibilityLicenseSpecifiedInputFile.java:47 VisibilityLicenseSpecifiedInputFile.getRawVisibility
            InputFileKind::VisibilityLicenseSpecified(data) => data.visibility.clone(),
            // Java: com/google/devtools/build/lib/packages/PrivateVisibilityInputFile.java:33 PrivateVisibilityInputFile.getRawVisibility
            InputFileKind::PrivateVisibility => Some(RuleVisibility::Private),
        }
    }

    // Java: com/google/devtools/build/lib/packages/InputFile.java:88 InputFile.isConfigurable
    pub fn is_configurable(&self) -> bool {
        false
    }

    // Java: com/google/devtools/build/lib/packages/InputFile.java:92 InputFile.isLicenseSpecified
    pub fn is_license_specified(&self) -> bool {
        match self.kind() {
            // Java: com/google/devtools/build/lib/packages/VisibilityLicenseSpecifiedInputFile.java:52 VisibilityLicenseSpecifiedInputFile.isLicenseSpecified
            InputFileKind::VisibilityLicenseSpecified(data) => {
                data.license.as_ref().is_some_and(License::is_specified)
            }
            _ => false,
        }
    }

    // Java: com/google/devtools/build/lib/packages/InputFile.java:97 InputFile.getLicense
    pub fn get_license(&self) -> License {
        match self.kind() {
            // Java: com/google/devtools/build/lib/packages/VisibilityLicenseSpecifiedInputFile.java:57 VisibilityLicenseSpecifiedInputFile.getLicense
            InputFileKind::VisibilityLicenseSpecified(data) => match &data.license {
                Some(license) => license.clone(),
                None => self
                    .package_declarations
                    .get_package_args()
                    .license()
                    .cloned()
                    .expect("NullPointerException: package license"),
            },
            _ => License::no_license(),
        }
    }

    // Java: com/google/devtools/build/lib/packages/InputFile.java:108 InputFile.getPath
    pub fn get_path(&self) -> Path {
        self.package_metadata
            .get_package_directory()
            .get_relative_str(self.label.get_name())
    }

    // Java: com/google/devtools/build/lib/packages/InputFile.java:116 InputFile.getExecPath
    pub fn get_exec_path(&self, sibling_repository_layout: bool) -> PathFragment {
        self.label
            .get_repository()
            .get_exec_path(sibling_repository_layout)
            .get_relative_str(self.label.get_package_name())
            .get_relative_str(self.label.get_name())
    }

    /// Java `InputFile.targetKind()`: `"source file"`.
    // Java: com/google/devtools/build/lib/packages/InputFile.java:141 InputFile.targetKind
    pub fn target_kind() -> &'static str {
        "source file"
    }
}

impl fmt::Display for InputFile {
    // Java: com/google/devtools/build/lib/packages/FileTarget.java:57 FileTarget.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}({})", InputFile::target_kind(), self.label)
    }
}

impl TargetData for InputFile {
    // Java: com/google/devtools/build/lib/packages/InputFile.java:125 InputFile.getTargetKind
    fn get_target_kind(&self) -> String {
        InputFile::target_kind().to_owned()
    }

    // Java: com/google/devtools/build/lib/packages/InputFile.java:136 InputFile.getLocation
    fn get_location(&self) -> Location {
        self.location.to_location(&self.package_metadata)
    }

    fn get_label(&self) -> &Label {
        &self.label
    }

    // Java: com/google/devtools/build/lib/packages/FileTarget.java:52 FileTarget.isFile
    fn is_file(&self) -> bool {
        true
    }

    // Java: com/google/devtools/build/lib/packages/InputFile.java:146 InputFile.isInputFile
    fn is_input_file(&self) -> bool {
        true
    }

    // Java: com/google/devtools/build/lib/packages/InputFile.java:151 InputFile.getInputPath
    fn get_input_path(&self) -> Option<Path> {
        Some(self.get_path())
    }
}

impl InputFile {
    /// The cell that holds this target's packageoid.
    pub(crate) fn packageoid_cell(&self) -> &crate::package::PackageoidCell {
        &self.packageoid
    }
}
