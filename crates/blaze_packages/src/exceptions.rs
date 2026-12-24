//! Ports `packages/NoSuchThingException.java`, `NoSuchPackageException.java`,
//! `NoSuchTargetException.java`, `BuildFileNotFoundException.java`,
//! `BuildFileContainsErrorsException.java`, `InvalidPackageNameException.java`,
//! `ErrorDeterminingRepositoryException.java` and `RepositoryFetchException.java`.
//!
//! Java's subclasses of `NoSuchPackageException` are a [`NoSuchPackageKind`] on one struct (the
//! kind decides `getMessage()`); `catch (BuildFileNotFoundException e)` becomes a kind check.

use std::fmt;

use blaze_cmdline::Label;
use blaze_cmdline::PackageIdentifier;

/// Java `FailureDetails.PackageLoading.Code` (src/main/protobuf/failure_details.proto).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PackageLoadingCode {
    PackageLoadingUnknown = 0,
    WorkspaceFileError = 1,
    MaxComputationStepsExceeded = 2,
    BuildFileMissing = 3,
    RepositoryMissing = 4,
    PersistentInconsistentFilesystemError = 5,
    TransientInconsistentFilesystemError = 6,
    InvalidName = 7,
    EvalGlobsSymlinkError = 9,
    ImportStarlarkFileError = 10,
    PackageMissing = 11,
    TargetMissing = 12,
    NoSuchThing = 13,
    GlobIoException = 14,
    DuplicateLabel = 15,
    InvalidPackageSpecification = 16,
    SyntaxError = 17,
    EnvironmentInDifferentPackage = 18,
    DefaultEnvironmentUndeclared = 19,
    EnvironmentInMultipleGroups = 20,
    EnvironmentDoesNotExist = 21,
    EnvironmentInvalid = 22,
    EnvironmentNotInGroup = 23,
    PackageNameInvalid = 24,
    StarlarkEvalError = 25,
    LicenseParseFailure = 26,
    DistributionsParseFailure = 27,
    LabelCrossesPackageBoundary = 28,
    BuiltinsInjectionFailure = 29,
    SymlinkCycleOrInfiniteExpansion = 30,
    OtherIoException = 31,
    BadRepoFile = 32,
    BadIgnoredDirectories = 33,
}

impl PackageLoadingCode {
    /// The value with this number of the proto enum, or `None` for a number that is no value of
    /// it (Java's generated `FailureDetails.PackageLoading.Code.forNumber`,
    /// src/main/protobuf/failure_details.proto).
    ///
    /// PORT: Java's `DetailedExitCode` passes the `FailureDetail` proto on; the reduced
    /// [`DetailedExitCode`] here keeps a `PackageLoadingCode`, so a code held as a blaze_util
    /// `FailureDetail` is turned back into it through this.
    pub fn from_number(number: i32) -> Option<PackageLoadingCode> {
        use PackageLoadingCode::*;
        Some(match number {
            0 => PackageLoadingUnknown,
            1 => WorkspaceFileError,
            2 => MaxComputationStepsExceeded,
            3 => BuildFileMissing,
            4 => RepositoryMissing,
            5 => PersistentInconsistentFilesystemError,
            6 => TransientInconsistentFilesystemError,
            7 => InvalidName,
            9 => EvalGlobsSymlinkError,
            10 => ImportStarlarkFileError,
            11 => PackageMissing,
            12 => TargetMissing,
            13 => NoSuchThing,
            14 => GlobIoException,
            15 => DuplicateLabel,
            16 => InvalidPackageSpecification,
            17 => SyntaxError,
            18 => EnvironmentInDifferentPackage,
            19 => DefaultEnvironmentUndeclared,
            20 => EnvironmentInMultipleGroups,
            21 => EnvironmentDoesNotExist,
            22 => EnvironmentInvalid,
            23 => EnvironmentNotInGroup,
            24 => PackageNameInvalid,
            25 => StarlarkEvalError,
            26 => LicenseParseFailure,
            27 => DistributionsParseFailure,
            28 => LabelCrossesPackageBoundary,
            29 => BuiltinsInjectionFailure,
            30 => SymlinkCycleOrInfiniteExpansion,
            31 => OtherIoException,
            32 => BadRepoFile,
            33 => BadIgnoredDirectories,
            _ => return None,
        })
    }
}

/// The category-specific code of a failure detail.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FailureCode {
    PackageLoading(PackageLoadingCode),
    /// Another `FailureDetail` category, as `<Category>.<CODE>` (ported with its crate).
    Other(String),
}

/// Java `util/DetailedExitCode` reduced to its `FailureDetail` message and code (the exit
/// code follows from the code; ported with blaze_runtime).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DetailedExitCode {
    pub message: String,
    pub code: FailureCode,
}

impl DetailedExitCode {
    pub fn package_loading(message: impl Into<String>, code: PackageLoadingCode) -> Self {
        DetailedExitCode {
            message: message.into(),
            code: FailureCode::PackageLoading(code),
        }
    }

    /// The lib/util `DetailedExitCode` this reduction stands for (Java keeps only that one):
    /// its `FailureDetail` has this message and the category and code named by [`FailureCode`].
    ///
    /// Panics (Java: `IllegalArgumentException` of `Enum.valueOf`) when an `Other` name is not a
    /// `<Category>[.<CODE>]` of failure_details.proto: that is a bug at the site that made it.
    // Java: com/google/devtools/build/lib/util/DetailedExitCode.java:86 DetailedExitCode.of
    pub fn to_util(&self) -> blaze_util::DetailedExitCode {
        match &self.code {
            FailureCode::PackageLoading(code) => blaze_util::DetailedExitCode::of_category_value(
                self.message.clone(),
                "PackageLoading",
                *code as i32,
            ),
            FailureCode::Other(name) => {
                let (category, code) = match name.split_once('.') {
                    Some((category, code)) => (category, Some(code)),
                    None => (name.as_str(), None),
                };
                blaze_util::DetailedExitCode::of_category_name(self.message.clone(), category, code)
            }
        }
        .unwrap_or_else(|| {
            panic!(
                "IllegalArgumentException: no FailureDetail code {:?}",
                self.code
            )
        })
    }

    /// The reduced form of a lib/util `DetailedExitCode`: the message of its `FailureDetail`, a
    /// `PackageLoading` code as [`FailureCode::PackageLoading`] and any other category and code by
    /// name as [`FailureCode::Other`] (`<Category>.<CODE>`). The inverse of [`Self::to_util`].
    ///
    /// PORT: no Java counterpart: Java passes the `DetailedExitCode` on whole. The reduced form
    /// keeps a message and a category code only, so this panics where Java's object holds more:
    /// - no `FailureDetail` (`DetailedExitCode.success()`), or a `FailureDetail` without a
    ///   category;
    /// - a category field besides `code` set (`Spawn.catastrophic`, `Spawn.spawn_exit_code`,
    ///   `Crash.causes`, `Crash.oom_cause_category`, `IncludeScanning.package_loading_code`).
    ///   This is a limit of the reduced form, not Java behaviour. The caller, the
    ///   `TargetParsingException` cause of blaze_sky_analysis dependency_resolver.rs
    ///   `toolchain_exception_detailed_exit_code`, passes `TargetPatterns` or `PackageLoading`
    ///   codes and never such a field; a caller that could must extend the reduced form first;
    /// - a code number that is no value of its category's `Code` enum. This arm is a guard, not
    ///   an error of valid input: blaze_util `DetailedExitCode::of` panics on such a number (it
    ///   has no metadata), so only `DetailedExitCode::of_exit_code` of a hand-built
    ///   `FailureDetail` can carry one.
    pub fn from_util(detailed_exit_code: &blaze_util::DetailedExitCode) -> DetailedExitCode {
        use blaze_protos::failure_details::failure_detail::Category;
        let failure_detail = detailed_exit_code
            .get_failure_detail()
            .unwrap_or_else(|| panic!("DetailedExitCode::from_util: no FailureDetail (a success)"));
        let category = failure_detail.category.as_ref().unwrap_or_else(|| {
            panic!(
                "DetailedExitCode::from_util: a FailureDetail without a category: {:?}",
                failure_detail
            )
        });
        let (category_name, code_name) =
            blaze_util::DetailedExitCode::category_and_code_names(category);
        let other_field = match category {
            Category::Spawn(s) if s.catastrophic => Some("catastrophic"),
            Category::Spawn(s) if s.spawn_exit_code != 0 => Some("spawn_exit_code"),
            Category::Crash(c) if !c.causes.is_empty() => Some("causes"),
            Category::Crash(c) if c.oom_cause_category != 0 => Some("oom_cause_category"),
            Category::IncludeScanning(i) if i.package_loading_code != 0 => {
                Some("package_loading_code")
            }
            _ => None,
        };
        if let Some(field) = other_field {
            panic!(
                "DetailedExitCode::from_util: {category_name}.{field} is set, which the reduced \
                 form does not keep: {failure_detail:?}"
            );
        }
        let code = match category {
            Category::PackageLoading(p) => {
                PackageLoadingCode::from_number(p.code).map(FailureCode::PackageLoading)
            }
            _ => code_name.map(|code| FailureCode::Other(format!("{category_name}.{code}"))),
        }
        .unwrap_or_else(|| {
            panic!(
                "DetailedExitCode::from_util: the code of {category:?} is no value of \
                 {category_name}.Code"
            )
        });
        DetailedExitCode {
            message: failure_detail.message.clone(),
            code,
        }
    }
}

/// The Java subclass of a [`NoSuchPackageException`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NoSuchPackageKind {
    /// Plain `NoSuchPackageException`.
    NoSuchPackage,
    // Java: com/google/devtools/build/lib/packages/BuildFileNotFoundException.java BuildFileNotFoundException
    BuildFileNotFound,
    // Java: com/google/devtools/build/lib/packages/BuildFileContainsErrorsException.java BuildFileContainsErrorsException
    BuildFileContainsErrors,
    // Java: com/google/devtools/build/lib/packages/InvalidPackageNameException.java InvalidPackageNameException
    InvalidPackageName,
    // Java: com/google/devtools/build/lib/packages/RepositoryFetchException.java RepositoryFetchException
    RepositoryFetch,
    // Java: com/google/devtools/build/lib/packages/PackageValidator.java:28 PackageValidator.InvalidPackageException
    InvalidPackage,
}

impl NoSuchPackageKind {
    /// The Java class's name (`Class.getName()`, as `Throwable.toString()` prints it).
    pub fn java_class_name(self) -> &'static str {
        match self {
            NoSuchPackageKind::NoSuchPackage => {
                "com.google.devtools.build.lib.packages.NoSuchPackageException"
            }
            NoSuchPackageKind::BuildFileNotFound => {
                "com.google.devtools.build.lib.packages.BuildFileNotFoundException"
            }
            NoSuchPackageKind::BuildFileContainsErrors => {
                "com.google.devtools.build.lib.packages.BuildFileContainsErrorsException"
            }
            NoSuchPackageKind::InvalidPackageName => {
                "com.google.devtools.build.lib.packages.InvalidPackageNameException"
            }
            NoSuchPackageKind::RepositoryFetch => {
                "com.google.devtools.build.lib.packages.RepositoryFetchException"
            }
            NoSuchPackageKind::InvalidPackage => {
                "com.google.devtools.build.lib.packages.PackageValidator$InvalidPackageException"
            }
        }
    }
}

/// Java `NoSuchPackageException` (and subclasses, see [`NoSuchPackageKind`]).
// Java: com/google/devtools/build/lib/packages/NoSuchPackageException.java:27 NoSuchPackageException
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoSuchPackageException {
    kind: NoSuchPackageKind,
    package_id: PackageIdentifier,
    /// Java `super.getMessage()` (the raw message).
    message: String,
    /// The message of the Java `cause`, if any.
    cause: Option<String>,
    detailed_exit_code: Option<DetailedExitCode>,
}

impl NoSuchPackageException {
    // Java: com/google/devtools/build/lib/packages/NoSuchPackageException.java:31 NoSuchPackageException.<init>
    pub fn new(package_id: PackageIdentifier, message: impl Into<String>) -> Self {
        NoSuchPackageException {
            kind: NoSuchPackageKind::NoSuchPackage,
            package_id,
            message: message.into(),
            cause: None,
            detailed_exit_code: None,
        }
    }

    /// The general constructor: any kind, optional cause message and detailed exit code.
    // Java: com/google/devtools/build/lib/packages/NoSuchPackageException.java:45 NoSuchPackageException.<init>
    pub fn of_kind(
        kind: NoSuchPackageKind,
        package_id: PackageIdentifier,
        message: impl Into<String>,
        cause: Option<String>,
        detailed_exit_code: Option<DetailedExitCode>,
    ) -> Self {
        NoSuchPackageException {
            kind,
            package_id,
            message: message.into(),
            cause,
            detailed_exit_code,
        }
    }

    /// Java `new NoSuchPackageException(packageId, message, detailedExitCode)`.
    // Java: com/google/devtools/build/lib/packages/NoSuchPackageException.java:39 NoSuchPackageException.<init>
    pub fn with_detailed_exit_code(
        package_id: PackageIdentifier,
        message: impl Into<String>,
        detailed_exit_code: DetailedExitCode,
    ) -> Self {
        Self::of_kind(
            NoSuchPackageKind::NoSuchPackage,
            package_id,
            message,
            None,
            Some(detailed_exit_code),
        )
    }

    /// Java `new PackageValidator.InvalidPackageException(pkgId, message, detailedExitCode)`.
    // Java: com/google/devtools/build/lib/packages/PackageValidator.java:33 PackageValidator.InvalidPackageException.<init>
    pub fn invalid_package_with_detailed_exit_code(
        package_id: PackageIdentifier,
        message: impl Into<String>,
        detailed_exit_code: DetailedExitCode,
    ) -> Self {
        Self::of_kind(
            NoSuchPackageKind::InvalidPackage,
            package_id,
            message,
            None,
            Some(detailed_exit_code),
        )
    }

    /// Java `new PackageValidator.InvalidPackageException(pkgId, message)`.
    // Java: com/google/devtools/build/lib/packages/PackageValidator.java:29 PackageValidator.InvalidPackageException.<init>
    pub fn invalid_package(package_id: PackageIdentifier, message: impl Into<String>) -> Self {
        Self::of_kind(
            NoSuchPackageKind::InvalidPackage,
            package_id,
            message,
            None,
            None,
        )
    }

    /// Java `new NoSuchPackageException(packageId, message, cause)`.
    // Java: com/google/devtools/build/lib/packages/NoSuchPackageException.java:34 NoSuchPackageException.<init>
    pub fn with_cause(
        package_id: PackageIdentifier,
        message: impl Into<String>,
        cause: impl Into<String>,
    ) -> Self {
        Self::of_kind(
            NoSuchPackageKind::NoSuchPackage,
            package_id,
            message,
            Some(cause.into()),
            None,
        )
    }

    /// Java `new BuildFileNotFoundException(packageIdentifier, message, detailedExitCode)`.
    // Java: com/google/devtools/build/lib/packages/BuildFileNotFoundException.java:37 BuildFileNotFoundException.<init>
    pub fn build_file_not_found_with_detailed_exit_code(
        package_id: PackageIdentifier,
        message: impl Into<String>,
        detailed_exit_code: DetailedExitCode,
    ) -> Self {
        Self::of_kind(
            NoSuchPackageKind::BuildFileNotFound,
            package_id,
            message,
            None,
            Some(detailed_exit_code),
        )
    }

    /// Java `new BuildFileNotFoundException(packageIdentifier, message)`.
    // Java: com/google/devtools/build/lib/packages/BuildFileNotFoundException.java:27 BuildFileNotFoundException.<init>
    pub fn build_file_not_found(package_id: PackageIdentifier, message: impl Into<String>) -> Self {
        Self::of_kind(
            NoSuchPackageKind::BuildFileNotFound,
            package_id,
            message,
            None,
            None,
        )
    }

    /// Java `new BuildFileContainsErrorsException(packageIdentifier)`: "Package '<name>' contains
    /// errors".
    // Java: com/google/devtools/build/lib/packages/BuildFileContainsErrorsException.java:28 BuildFileContainsErrorsException.<init>
    pub fn build_file_contains_errors(package_id: PackageIdentifier) -> Self {
        let message = format!(
            "Package '{}' contains errors",
            package_id.get_package_fragment().get_path_string()
        );
        Self::of_kind(
            NoSuchPackageKind::BuildFileContainsErrors,
            package_id,
            message,
            None,
            None,
        )
    }

    /// Java `new BuildFileContainsErrorsException(packageIdentifier, message)`.
    // Java: com/google/devtools/build/lib/packages/BuildFileContainsErrorsException.java:36 BuildFileContainsErrorsException.<init>
    pub fn build_file_contains_errors_with_message(
        package_id: PackageIdentifier,
        message: impl Into<String>,
        detailed_exit_code: Option<DetailedExitCode>,
    ) -> Self {
        Self::of_kind(
            NoSuchPackageKind::BuildFileContainsErrors,
            package_id,
            message,
            None,
            detailed_exit_code,
        )
    }

    /// Java `new InvalidPackageNameException(packageIdentifier, message[, detailedExitCode])`.
    // Java: com/google/devtools/build/lib/packages/InvalidPackageNameException.java:23 InvalidPackageNameException.<init>
    pub fn invalid_package_name(
        package_id: PackageIdentifier,
        message: impl Into<String>,
        detailed_exit_code: Option<DetailedExitCode>,
    ) -> Self {
        Self::of_kind(
            NoSuchPackageKind::InvalidPackageName,
            package_id,
            message,
            None,
            detailed_exit_code,
        )
    }

    /// Java `new RepositoryFetchException(packageIdentifier, message)`.
    // Java: com/google/devtools/build/lib/packages/RepositoryFetchException.java:23 RepositoryFetchException.<init>
    pub fn repository_fetch(package_id: PackageIdentifier, message: impl Into<String>) -> Self {
        Self::of_kind(
            NoSuchPackageKind::RepositoryFetch,
            package_id,
            message,
            None,
            None,
        )
    }

    pub fn kind(&self) -> NoSuchPackageKind {
        self.kind
    }

    pub fn get_cause(&self) -> Option<&str> {
        self.cause.as_deref()
    }

    // Java: com/google/devtools/build/lib/packages/NoSuchPackageException.java:58 NoSuchPackageException.getPackageId
    pub fn get_package_id(&self) -> &PackageIdentifier {
        &self.package_id
    }

    // Java: com/google/devtools/build/lib/packages/NoSuchPackageException.java:62 NoSuchPackageException.getRawMessage
    pub fn get_raw_message(&self) -> &str {
        &self.message
    }

    /// Java `getMessage()`; `BuildFileContainsErrorsException` overrides the prefix.
    // Java: com/google/devtools/build/lib/packages/NoSuchPackageException.java:67 NoSuchPackageException.getMessage
    // Java: com/google/devtools/build/lib/packages/BuildFileContainsErrorsException.java:57 BuildFileContainsErrorsException.getMessage
    pub fn get_message(&self) -> String {
        match self.kind {
            NoSuchPackageKind::BuildFileContainsErrors => format!(
                "error loading package '{}': {}",
                self.package_id,
                self.get_raw_message()
            ),
            _ => format!(
                "no such package '{}': {}",
                self.package_id,
                self.get_raw_message()
            ),
        }
    }

    // Java: com/google/devtools/build/lib/packages/NoSuchPackageException.java:72 NoSuchPackageException.hasExplicitDetailedExitCode
    pub fn has_explicit_detailed_exit_code(&self) -> bool {
        self.detailed_exit_code.is_some()
    }

    // Java: com/google/devtools/build/lib/packages/NoSuchPackageException.java:77 NoSuchPackageException.getDetailedExitCode
    pub fn get_detailed_exit_code(&self) -> DetailedExitCode {
        match &self.detailed_exit_code {
            Some(d) => d.clone(),
            // Java: com/google/devtools/build/lib/packages/NoSuchPackageException.java:84 NoSuchPackageException.defaultDetailedExitCode
            None => DetailedExitCode::package_loading(
                self.get_message(),
                PackageLoadingCode::PackageMissing,
            ),
        }
    }
}

impl fmt::Display for NoSuchPackageException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.get_message())
    }
}

impl std::error::Error for NoSuchPackageException {}

/// Java `NoSuchTargetException`.
// Java: com/google/devtools/build/lib/packages/NoSuchTargetException.java:27 NoSuchTargetException
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoSuchTargetException {
    message: String,
    label: Option<Label>,
    has_target: bool,
    detailed_exit_code: Option<DetailedExitCode>,
}

impl NoSuchTargetException {
    // Java: com/google/devtools/build/lib/packages/NoSuchTargetException.java:29 NoSuchTargetException.createForParentPropagation
    pub fn create_for_parent_propagation(label: Label) -> Self {
        Self::for_target_in_error(label)
    }

    // Java: com/google/devtools/build/lib/packages/NoSuchTargetException.java:36 NoSuchTargetException.<init>
    pub fn new(message: impl Into<String>) -> Self {
        NoSuchTargetException {
            message: message.into(),
            label: None,
            has_target: false,
            detailed_exit_code: None,
        }
    }

    /// Java `NoSuchTargetException(Label, String)`: "no such target '<label>': <message>".
    // Java: com/google/devtools/build/lib/packages/NoSuchTargetException.java:43 NoSuchTargetException.<init>
    pub fn with_label(label: Label, message: &str) -> Self {
        NoSuchTargetException {
            message: format!("no such target '{label}': {message}"),
            label: Some(label),
            has_target: false,
            detailed_exit_code: None,
        }
    }

    /// Java `NoSuchTargetException(Target targetInError)` / `(Label)`: the target exists but
    /// its package is in error.
    // Java: com/google/devtools/build/lib/packages/NoSuchTargetException.java:54 NoSuchTargetException.<init>
    pub fn for_target_in_error(label: Label) -> Self {
        NoSuchTargetException {
            message: format!("Target '{label}' contains an error and its package is in error"),
            label: Some(label),
            has_target: true,
            detailed_exit_code: None,
        }
    }

    /// Like [`NoSuchTargetException::with_label`] with an explicit detailed exit code.
    // Java: com/google/devtools/build/lib/packages/NoSuchThingException.java:46 NoSuchThingException.<init>
    pub fn with_detailed_exit_code(mut self, detailed_exit_code: DetailedExitCode) -> Self {
        self.detailed_exit_code = Some(detailed_exit_code);
        self
    }

    pub fn get_message(&self) -> &str {
        &self.message
    }

    // Java: com/google/devtools/build/lib/packages/NoSuchTargetException.java:73 NoSuchTargetException.getLabel
    pub fn get_label(&self) -> Option<&Label> {
        self.label.as_ref()
    }

    // Java: com/google/devtools/build/lib/packages/NoSuchTargetException.java:77 NoSuchTargetException.hasTarget
    pub fn has_target(&self) -> bool {
        self.has_target
    }

    // Java: com/google/devtools/build/lib/packages/NoSuchTargetException.java:82 NoSuchTargetException.getDetailedExitCode
    pub fn get_detailed_exit_code(&self) -> DetailedExitCode {
        match &self.detailed_exit_code {
            Some(d) => d.clone(),
            None => DetailedExitCode::package_loading(
                self.message.clone(),
                PackageLoadingCode::TargetMissing,
            ),
        }
    }
}

impl fmt::Display for NoSuchTargetException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for NoSuchTargetException {}

// PORT: skipped, the (message, cause) constructor has no caller in Bazel 9.3.2: ErrorDeterminingRepositoryException.<init>
/// Java `ErrorDeterminingRepositoryException`.
// Java: com/google/devtools/build/lib/packages/ErrorDeterminingRepositoryException.java:20 ErrorDeterminingRepositoryException
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct ErrorDeterminingRepositoryException {
    pub message: String,
}

impl ErrorDeterminingRepositoryException {
    // Java: com/google/devtools/build/lib/packages/ErrorDeterminingRepositoryException.java:21 ErrorDeterminingRepositoryException.<init>
    pub fn new(message: impl Into<String>) -> Self {
        ErrorDeterminingRepositoryException {
            message: message.into(),
        }
    }
}

/// Java `NoSuchThingException` and its subclasses.
// Java: com/google/devtools/build/lib/packages/NoSuchThingException.java:27 NoSuchThingException
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NoSuchThingException {
    #[error("{0}")]
    Package(#[from] NoSuchPackageException),
    #[error("{0}")]
    Target(#[from] NoSuchTargetException),
    #[error("{0}")]
    ErrorDeterminingRepository(#[from] ErrorDeterminingRepositoryException),
    /// A plain `NoSuchThingException(message[, detailedExitCode])`.
    #[error("{message}")]
    Other {
        message: String,
        detailed_exit_code: Option<DetailedExitCode>,
    },
}

impl NoSuchThingException {
    /// Java `getMessage()`.
    pub fn get_message(&self) -> String {
        self.to_string()
    }

    // Java: com/google/devtools/build/lib/packages/NoSuchThingException.java:54 NoSuchThingException.getDetailedExitCode
    pub fn get_detailed_exit_code(&self) -> DetailedExitCode {
        match self {
            NoSuchThingException::Package(e) => e.get_detailed_exit_code(),
            NoSuchThingException::Target(e) => e.get_detailed_exit_code(),
            // Java: com/google/devtools/build/lib/packages/NoSuchThingException.java:63 NoSuchThingException.defaultDetailedExitCode
            NoSuchThingException::ErrorDeterminingRepository(e) => {
                DetailedExitCode::package_loading(
                    e.message.clone(),
                    PackageLoadingCode::NoSuchThing,
                )
            }
            NoSuchThingException::Other {
                message,
                detailed_exit_code,
            } => detailed_exit_code.clone().unwrap_or_else(|| {
                DetailedExitCode::package_loading(message.clone(), PackageLoadingCode::NoSuchThing)
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DetailedExitCode, FailureCode, PackageLoadingCode};
    use blaze_protos::failure_details as fd;
    use blaze_protos::failure_details::failure_detail::Category;

    /// The proto's `SCREAMING_SNAKE` value name in the enum's `CamelCase`.
    fn camel(proto_name: &str) -> String {
        proto_name
            .split('_')
            .map(|part| {
                let lower = part.to_ascii_lowercase();
                let mut chars = lower.chars();
                match chars.next() {
                    Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                    None => String::new(),
                }
            })
            .collect()
    }

    // PORT: Blaze-only: checks the port's PackageLoadingCode against every value of the proto
    // enum it stands for (failure_details.proto PackageLoading.Code), read from the descriptor
    // pool, so a value the enum lacks or names differently fails here.
    #[test]
    fn blaze_only_package_loading_code_from_number_agrees_with_failure_details_proto() {
        let code = blaze_protos::descriptors::pool()
            .find_enum_type_by_name("failure_details.PackageLoading.Code")
            .expect("failure_details.PackageLoading.Code in the descriptor pool");
        assert!(!code.values.is_empty());
        for value in &code.values {
            let c = PackageLoadingCode::from_number(value.number).unwrap_or_else(|| {
                panic!(
                    "no PackageLoadingCode for {} = {}",
                    value.name, value.number
                )
            });
            assert_eq!(c as i32, value.number, "{}", value.name);
            assert_eq!(format!("{c:?}"), camel(&value.name), "{}", value.name);
        }
        for number in -1..=64 {
            if code.values.iter().all(|v| v.number != number) {
                assert_eq!(PackageLoadingCode::from_number(number), None, "{number}");
            }
        }
    }

    // PORT: Blaze-only: every category of failure_details.FailureDetail and every value of its
    // Code enum, read from the descriptor pool, survives lib/util DetailedExitCode -> from_util
    // -> to_util unchanged, with a PackageLoading code as FailureCode::PackageLoading.
    #[test]
    fn blaze_only_from_util_round_trips_every_category_and_code() {
        let pool = blaze_protos::descriptors::pool();
        let failure_detail = pool
            .find_message_type_by_name("failure_details.FailureDetail")
            .expect("failure_details.FailureDetail in the descriptor pool");
        let mut categories = 0;
        let mut package_loading_codes = 0;
        for field in &failure_detail.fields {
            if field.get_real_containing_oneof().map(|o| o.name.as_str()) != Some("category") {
                continue;
            }
            categories += 1;
            let category = field.get_message_type();
            let code = pool
                .find_enum_type_by_name(&format!("{}.Code", category.full_name))
                .unwrap_or_else(|| panic!("{}.Code in the descriptor pool", category.full_name));
            assert!(!code.values.is_empty(), "{}", category.full_name);
            for value in &code.values {
                let util = blaze_util::DetailedExitCode::of_category_value(
                    "a message",
                    &category.name,
                    value.number,
                )
                .unwrap_or_else(|| panic!("{}.{}", category.name, value.name));
                let reduced = DetailedExitCode::from_util(&util);
                assert_eq!(reduced.message, "a message");
                if category.name == "PackageLoading" {
                    package_loading_codes += 1;
                    match reduced.code {
                        FailureCode::PackageLoading(c) => {
                            assert_eq!(c as i32, value.number, "{}", value.name)
                        }
                        ref other => panic!("{}: {other:?}", value.name),
                    }
                } else {
                    assert_eq!(
                        reduced.code,
                        FailureCode::Other(format!("{}.{}", category.name, value.name))
                    );
                }
                assert_eq!(reduced.to_util(), util, "{}.{}", category.name, value.name);
            }
        }
        assert!(categories > 0);
        assert!(package_loading_codes > 0);
    }

    /// Runs `f`, which must panic with a message that contains `expected`.
    fn assert_panics_with(expected: &str, f: impl FnOnce()) {
        let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
            .expect_err("from_util did not panic");
        let message = payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default();
        assert!(
            message.contains(expected),
            "{expected:?} not in {message:?}"
        );
    }

    fn util_of(category: Option<Category>) -> blaze_util::DetailedExitCode {
        blaze_util::DetailedExitCode::of_exit_code(
            blaze_util::ExitCode::BUILD_FAILURE,
            fd::FailureDetail {
                message: "a message".to_owned(),
                category,
            },
        )
    }

    // PORT: Blaze-only: what the reduced form cannot hold panics (from_util's doc): a success, a
    // FailureDetail without a category, and each category field besides `code`.
    #[test]
    fn blaze_only_from_util_panics_on_what_the_reduced_form_does_not_keep() {
        assert_panics_with("no FailureDetail (a success)", || {
            DetailedExitCode::from_util(&blaze_util::DetailedExitCode::success());
        });
        assert_panics_with("a FailureDetail without a category", || {
            DetailedExitCode::from_util(&util_of(None));
        });
        let cases = [
            (
                "Spawn.catastrophic is set",
                Category::Spawn(fd::Spawn {
                    catastrophic: true,
                    ..Default::default()
                }),
            ),
            (
                "Spawn.spawn_exit_code is set",
                Category::Spawn(fd::Spawn {
                    spawn_exit_code: 1,
                    ..Default::default()
                }),
            ),
            (
                "Crash.causes is set",
                Category::Crash(fd::Crash {
                    causes: vec![fd::Throwable::default()],
                    ..Default::default()
                }),
            ),
            (
                "Crash.oom_cause_category is set",
                Category::Crash(fd::Crash {
                    oom_cause_category: 1,
                    ..Default::default()
                }),
            ),
            (
                "IncludeScanning.package_loading_code is set",
                Category::IncludeScanning(fd::IncludeScanning {
                    package_loading_code: 1,
                    ..Default::default()
                }),
            ),
        ];
        for (expected, category) in cases {
            assert_panics_with(expected, || {
                DetailedExitCode::from_util(&util_of(Some(category)));
            });
        }
    }

    // PORT: Blaze-only: the guard of a code number that is no value of its Code enum, reachable
    // only through of_exit_code of a hand-built FailureDetail (8 is a gap of PackageLoading.Code).
    #[test]
    fn blaze_only_from_util_guards_a_code_that_is_no_value_of_its_enum() {
        assert_panics_with("is no value of PackageLoading.Code", || {
            DetailedExitCode::from_util(&util_of(Some(Category::PackageLoading(
                fd::PackageLoading {
                    code: 8,
                    ..Default::default()
                },
            ))));
        });
        assert_panics_with("is no value of Query.Code", || {
            DetailedExitCode::from_util(&util_of(Some(Category::Query(fd::Query {
                code: 1_000_000,
                ..Default::default()
            }))));
        });
    }
}
