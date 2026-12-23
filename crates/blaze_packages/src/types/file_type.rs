//! Port of `lib/util/FileType.java`, and of `lib/util/FileTypeSet.java` as far as attribute
//! definitions need it.
// PORT: move to blaze_util (lib/util) when a crate there needs it.

/// What a file type matches with: the extension list of `FileType.of` (Java's
/// `SingletonFileType` and `ListFileType`), or the `apply` body of an anonymous subclass.
#[derive(Clone)]
enum Matcher {
    Extensions(Vec<String>),
    /// `name` stands for the anonymous subclass: Java compares such types by reference.
    Custom {
        name: &'static str,
        apply: fn(&str) -> bool,
    },
}

// Java: com/google/devtools/build/lib/util/FileType.java:91 FileType.ListFileType.hashCode
// Java: com/google/devtools/build/lib/util/FileType.java:96 FileType.ListFileType.equals
// PORT: skipped (rust-idiom): a singleton type equals the list type of the same one extension
// here, where Java's SingletonFileType keeps reference equality: FileType.SingletonFileType
impl PartialEq for Matcher {
    fn eq(&self, other: &Matcher) -> bool {
        match (self, other) {
            (Matcher::Extensions(a), Matcher::Extensions(b)) => a == b,
            (Matcher::Custom { name: a, .. }, Matcher::Custom { name: b, .. }) => a == b,
            _ => false,
        }
    }
}

impl Eq for Matcher {}

impl std::hash::Hash for Matcher {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            Matcher::Extensions(extensions) => extensions.hash(state),
            Matcher::Custom { name, .. } => name.hash(state),
        }
    }
}

impl std::fmt::Debug for Matcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Matcher::Extensions(extensions) => {
                f.debug_tuple("Extensions").field(extensions).finish()
            }
            Matcher::Custom { name, .. } => f.debug_tuple("Custom").field(name).finish(),
        }
    }
}

/// A file type: a predicate over a path string.
// Java: com/google/devtools/build/lib/util/FileType.java:30 FileType
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FileType {
    matcher: Matcher,
}

impl FileType {
    /// The type of a file whose base name has no `.`.
    // Java: com/google/devtools/build/lib/util/FileType.java:34 FileType.NO_EXTENSION
    pub const NO_EXTENSION: FileType =
        FileType::custom("FileType.NO_EXTENSION", no_extension_apply);

    // Java: com/google/devtools/build/lib/util/FileType.java:43 FileType.of
    // Java: com/google/devtools/build/lib/util/FileType.java:47 FileType.of
    // Java: com/google/devtools/build/lib/util/FileType.java:51 FileType.of
    // Java: com/google/devtools/build/lib/util/FileType.java:58 FileType.SingletonFileType.<init>
    // Java: com/google/devtools/build/lib/util/FileType.java:76 FileType.ListFileType.<init>
    pub fn of(extensions: &[&str]) -> FileType {
        FileType {
            matcher: Matcher::Extensions(extensions.iter().map(|s| (*s).to_owned()).collect()),
        }
    }

    /// An anonymous subclass of `FileType` that overrides only `apply`. `name` stands for its
    /// identity in equality and hashing; its extensions are empty.
    pub const fn custom(name: &'static str, apply: fn(&str) -> bool) -> FileType {
        FileType {
            matcher: Matcher::Custom { name, apply },
        }
    }

    // Java: com/google/devtools/build/lib/util/FileType.java:148 FileType.getExtensions
    // Java: com/google/devtools/build/lib/util/FileType.java:68 FileType.SingletonFileType.getExtensions
    // Java: com/google/devtools/build/lib/util/FileType.java:86 FileType.ListFileType.getExtensions
    pub fn get_extensions(&self) -> &[String] {
        match &self.matcher {
            Matcher::Extensions(extensions) => extensions,
            Matcher::Custom { .. } => &[],
        }
    }

    /// `hasAnyExtension(path, extensions)` for the `of` types: `FileType.hasExtension` on Linux
    /// is `endsWith` (the case-insensitive branch is Windows only).
    // Java: com/google/devtools/build/lib/util/FileType.java:109 FileType.apply
    // Java: com/google/devtools/build/lib/util/FileType.java:63 FileType.SingletonFileType.apply
    // Java: com/google/devtools/build/lib/util/FileType.java:81 FileType.ListFileType.apply
    // Java: com/google/devtools/build/lib/util/FileType.java:115 FileType.hasExtension
    // Java: com/google/devtools/build/lib/util/FileType.java:131 FileType.hasAnyExtension
    // Java: com/google/devtools/build/lib/util/FileType.java:154 FileType.matches
    pub fn apply(&self, path: &str) -> bool {
        match &self.matcher {
            Matcher::Extensions(extensions) => {
                extensions.iter().any(|ext| path.ends_with(ext.as_str()))
            }
            Matcher::Custom { apply, .. } => apply(path),
        }
    }

    // Java: com/google/devtools/build/lib/util/FileType.java:159 FileType.matches
    pub fn matches_item<T: HasFileType + ?Sized>(&self, item: &T) -> bool {
        self.apply(item.file_path_for_file_type_matcher())
    }

    /// Whether any item matches one of `file_types`. Panics when `file_types` is empty, as
    /// Java's `checkState` throws.
    // Java: com/google/devtools/build/lib/util/FileType.java:182 FileType.contains
    pub fn contains<T: HasFileType>(
        items: impl IntoIterator<Item = T>,
        file_types: &[FileType],
    ) -> bool {
        if file_types.is_empty() {
            panic!("IllegalStateException: Must specify at least one file type");
        }
        let file_type_set = FileTypeSet::of(file_types.to_vec());
        items
            .into_iter()
            .any(|item| file_type_set.apply(item.file_path_for_file_type_matcher()))
    }

    // Java: com/google/devtools/build/lib/util/FileType.java:199 FileType.contains
    pub fn contains_item<T: HasFileType + ?Sized>(item: &T, file_types: &[FileType]) -> bool {
        FileTypeSet::of(file_types.to_vec()).apply(item.file_path_for_file_type_matcher())
    }

    // The three predicate helpers are the closures of the methods below.
    // Java: com/google/devtools/build/lib/util/FileType.java:203 FileType.typeMatchingPredicateFor
    // Java: com/google/devtools/build/lib/util/FileType.java:208 FileType.typeMatchingPredicateFor
    // Java: com/google/devtools/build/lib/util/FileType.java:213 FileType.typeMatchingPredicateFrom
    // PORT: skipped (rust-idiom): `filter` and `except` return the matching items at the time of
    // the call, where Java's Iterables.filter gives a view of the iterable; every caller at the
    // pin iterates the result once: FileType.filter, FileType.except

    // Java: com/google/devtools/build/lib/util/FileType.java:222 FileType.filter
    pub fn filter<T: HasFileType>(
        items: impl IntoIterator<Item = T>,
        predicate: impl Fn(&str) -> bool,
    ) -> Vec<T> {
        items
            .into_iter()
            .filter(|item| predicate(item.file_path_for_file_type_matcher()))
            .collect()
    }

    // Java: com/google/devtools/build/lib/util/FileType.java:231 FileType.filter
    pub fn filter_types<T: HasFileType>(
        items: impl IntoIterator<Item = T>,
        file_types: &[FileType],
    ) -> Vec<T> {
        FileType::filter_set(items, &FileTypeSet::of(file_types.to_vec()))
    }

    // Java: com/google/devtools/build/lib/util/FileType.java:240 FileType.filter
    pub fn filter_set<T: HasFileType>(
        items: impl IntoIterator<Item = T>,
        file_types: &FileTypeSet,
    ) -> Vec<T> {
        FileType::filter(items, |path| file_types.apply(path))
    }

    // Java: com/google/devtools/build/lib/util/FileType.java:249 FileType.filter
    pub fn filter_type<T: HasFileType>(
        items: impl IntoIterator<Item = T>,
        file_type: &FileType,
    ) -> Vec<T> {
        FileType::filter(items, |path| file_type.apply(path))
    }

    // Java: com/google/devtools/build/lib/util/FileType.java:258 FileType.except
    pub fn except<T: HasFileType>(
        items: impl IntoIterator<Item = T>,
        file_type: &FileType,
    ) -> Vec<T> {
        FileType::filter(items, |path| !file_type.apply(path))
    }

    // Java: com/google/devtools/build/lib/util/FileType.java:267 FileType.filterList
    pub fn filter_list_types<T: HasFileType>(
        items: impl IntoIterator<Item = T>,
        file_types: &[FileType],
    ) -> Vec<T> {
        if file_types.is_empty() {
            return Vec::new();
        }
        FileType::filter_list_set(items, &FileTypeSet::of(file_types.to_vec()))
    }

    // Java: com/google/devtools/build/lib/util/FileType.java:280 FileType.filterList
    pub fn filter_list_type<T: HasFileType>(
        items: impl IntoIterator<Item = T>,
        file_type: &FileType,
    ) -> Vec<T> {
        let mut result = Vec::new();
        for item in items {
            if file_type.apply(item.file_path_for_file_type_matcher()) {
                result.push(item);
            }
        }
        result
    }

    // Java: com/google/devtools/build/lib/util/FileType.java:295 FileType.filterList
    pub fn filter_list_set<T: HasFileType>(
        items: impl IntoIterator<Item = T>,
        file_type_set: &FileTypeSet,
    ) -> Vec<T> {
        let mut result = Vec::new();
        for item in items {
            if file_type_set.apply(item.file_path_for_file_type_matcher()) {
                result.push(item);
            }
        }
        result
    }
}

/// `FileType.NO_EXTENSION`'s `apply`: no `.` after the last `/`.
// Java: com/google/devtools/build/lib/util/FileType.java:37 FileType.apply
fn no_extension_apply(path: &str) -> bool {
    let last_slash_index = path.rfind('/').map_or(0, |i| i + 1);
    !path[last_slash_index..].contains('.')
}

/// `getExtensions().toString()`: `[.a, .b]`, and `[]` for a custom type.
// Java: com/google/devtools/build/lib/util/FileType.java:103 FileType.toString
impl std::fmt::Display for FileType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}]", self.get_extensions().join(", "))
    }
}

/// A value whose path a file type matches.
// Java: com/google/devtools/build/lib/util/FileType.java:166 FileType.HasFileType
pub trait HasFileType {
    // Java: com/google/devtools/build/lib/util/FileType.java:174 FileType.HasFileType.filePathForFileTypeMatcher
    fn file_path_for_file_type_matcher(&self) -> &str;
}

impl<T: HasFileType + ?Sized> HasFileType for &T {
    fn file_path_for_file_type_matcher(&self) -> &str {
        (**self).file_path_for_file_type_matcher()
    }
}

// Java: com/google/devtools/build/lib/vfs/Path.java:88 Path.filePathForFileTypeMatcher
impl HasFileType for blaze_vfs::Path {
    fn file_path_for_file_type_matcher(&self) -> &str {
        blaze_vfs::Path::file_path_for_file_type_matcher(self)
    }
}

// Java: com/google/devtools/build/lib/vfs/PathFragment.java:925 PathFragment.filePathForFileTypeMatcher
impl HasFileType for blaze_vfs::PathFragment {
    fn file_path_for_file_type_matcher(&self) -> &str {
        blaze_vfs::PathFragment::file_path_for_file_type_matcher(self)
    }
}

// PORT: the C++ file types are ported where the C++ rules use them: blaze_rules
// `cpp_file_types` builds them on this FileType (NO_EXTENSION included); blaze_actions
// `solib_symlink_action` matches Link.SHARED_LIBRARY_FILETYPES with its own extension lists.

/// A set of file types (Java `FileTypeSet`).
// Java: com/google/devtools/build/lib/util/FileTypeSet.java:29 FileTypeSet
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FileTypeSet {
    /// Java `FileTypeSet.ANY_FILE`.
    AnyFile,
    /// Java `FileTypeSet.NO_FILE`.
    NoFile,
    /// Java `FileTypeSet.of(...)`.
    Of(Vec<FileType>),
}

impl FileTypeSet {
    // Java: com/google/devtools/build/lib/util/FileTypeSet.java:84 FileTypeSet.of
    // Java: com/google/devtools/build/lib/util/FileTypeSet.java:97 FileTypeSet.of
    pub fn of(file_types: Vec<FileType>) -> FileTypeSet {
        // No file types: `NO_FILE` (whose `toString` is "no files").
        if file_types.is_empty() {
            return FileTypeSet::NoFile;
        }
        // `ImmutableSet.copyOf(fileTypes)`: duplicates collapse, first occurrence first.
        let mut unique: Vec<FileType> = Vec::with_capacity(file_types.len());
        for file_type in file_types {
            if !unique.contains(&file_type) {
                unique.push(file_type);
            }
        }
        FileTypeSet::Of(unique)
    }

    // Java: com/google/devtools/build/lib/util/FileTypeSet.java:130 FileTypeSet.apply
    // Java: com/google/devtools/build/lib/util/FileTypeSet.java:111 FileTypeSet.matches
    pub fn apply(&self, filename: &str) -> bool {
        match self {
            FileTypeSet::AnyFile => true,
            FileTypeSet::NoFile => false,
            FileTypeSet::Of(types) => types.iter().any(|t| t.apply(filename)),
        }
    }
}
