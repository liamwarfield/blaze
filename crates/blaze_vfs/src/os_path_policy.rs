//! Port of `OsPathPolicy`, `UnixOsPathPolicy` and `WindowsOsPathPolicy`.
//!
//! The host policy is Unix (Blaze runs on Linux). The Windows policy serves
//! `PathFragment.createForOs(path, WINDOWS)` (`PathFragment::create_for_os`), which a Linux
//! server reaches through a C++ toolchain whose execution platform is Windows.

/// Path is normalized.
// Java: com/google/devtools/build/lib/vfs/OsPathPolicy.java:24 OsPathPolicy.NORMALIZED
pub const NORMALIZED: i32 = 0;
/// Path requires normalization.
// Java: com/google/devtools/build/lib/vfs/OsPathPolicy.java:25 OsPathPolicy.NEEDS_NORMALIZE
pub const NEEDS_NORMALIZE: i32 = 1;

/// The differences in path style between OSs (Java `OsPathPolicy`).
///
/// Strings are Bazel "internal" strings: in Rust, UTF-8 `str` examined byte by byte, which is how
/// Bazel's Latin-1-coded internal strings behave.
// Java: com/google/devtools/build/lib/vfs/OsPathPolicy.java:23 OsPathPolicy
pub trait OsPathPolicy: Send + Sync {
    /// Returns required normalization level, passed to [`OsPathPolicy::normalize`].
    // Java: com/google/devtools/build/lib/vfs/OsPathPolicy.java:28 OsPathPolicy.needsToNormalize
    fn needs_to_normalize(&self, path: &str) -> i32;

    /// Returns the required normalization level if an already normalized string is concatenated
    /// with another normalized path fragment.
    // Java: com/google/devtools/build/lib/vfs/OsPathPolicy.java:36 OsPathPolicy.needsToNormalizeSuffix
    fn needs_to_normalize_suffix(&self, normalized_suffix: &str) -> i32;

    /// Normalizes the passed string according to the passed normalization level.
    // Java: com/google/devtools/build/lib/vfs/OsPathPolicy.java:43 OsPathPolicy.normalize
    fn normalize(&self, path: &str, normalization_level: i32) -> String;

    /// Returns the length of the mount, eg. 1 for unix '/'. 0 for relative paths.
    // Java: com/google/devtools/build/lib/vfs/OsPathPolicy.java:50 OsPathPolicy.getDriveStrLength
    fn get_drive_str_length(&self, path: &str) -> usize;

    /// Returns whether the unnormalized character c is a separator.
    // Java: com/google/devtools/build/lib/vfs/OsPathPolicy.java:53 OsPathPolicy.isSeparator
    fn is_separator(&self, c: u8) -> bool;

    /// Returns an additional character besides '/' for which `is_separator` is true. 0 means there
    /// is no such additional character.
    // Java: com/google/devtools/build/lib/vfs/OsPathPolicy.java:59 OsPathPolicy.additionalSeparator
    fn additional_separator(&self) -> u8;

    /// Modifies the given string to be suitable for execution on the OS represented by this
    /// policy.
    // Java: com/google/devtools/build/lib/vfs/OsPathPolicy.java:64 OsPathPolicy.postProcessPathStringForExecution
    fn post_process_path_string_for_execution(&self, callable_path_string: &str) -> String;
}

/// The policy for the OS of the machine running the server (Java `OsPathPolicy.HOST_POLICY`).
/// Always Unix in Blaze.
// Java: com/google/devtools/build/lib/vfs/OsPathPolicy.java:71 OsPathPolicy.HOST_POLICY
pub static HOST_POLICY: UnixOsPathPolicy = UnixOsPathPolicy;

/// Normalizes any '.' and '..' in-place in the segment array by shifting other segments to the
/// front. Returns the remaining number of items.
// Java: com/google/devtools/build/lib/vfs/OsPathPolicy.java:94 OsPathPolicy.Utils.removeRelativePaths
pub(crate) fn remove_relative_paths(
    segments: &mut [&str],
    starti: usize,
    is_absolute: bool,
) -> usize {
    let mut segment_count: usize = 0;
    let mut shift: usize = starti;
    let n = segments.len();
    for i in starti..n {
        let segment = segments[i];
        match segment {
            "." => {
                shift += 1;
                continue;
            }
            ".." => {
                if segment_count > 0 && segments[segment_count - 1] != ".." {
                    // Remove the last segment, if there is one and it is not "..". This
                    // means that the resulting path can still contain ".."
                    // segments at the beginning.
                    segment_count -= 1;
                    shift += 2;
                    continue;
                } else if is_absolute {
                    // If this is absolute, then just pop it the ".." off and remain at root
                    shift += 1;
                    continue;
                }
                // Fall through to add it to the segment list (Java `switch` fallthrough).
            }
            _ => {}
        }
        segment_count += 1;
        if shift > 0 {
            segments[i - shift] = segments[i];
        }
    }
    segment_count
}

/// The Unix path policy (Java `UnixOsPathPolicy`).
#[derive(Debug, Clone, Copy, Default)]
pub struct UnixOsPathPolicy;

impl OsPathPolicy for UnixOsPathPolicy {
    // Java: com/google/devtools/build/lib/vfs/UnixOsPathPolicy.java:27 UnixOsPathPolicy.needsToNormalize
    fn needs_to_normalize(&self, path: &str) -> i32 {
        let mut dot_count = 0;
        let mut prev_char: u8 = 0;
        for &c in path.as_bytes() {
            if c == b'\\' {
                return NEEDS_NORMALIZE;
            }
            if c == b'/' {
                if prev_char == b'/' {
                    return NEEDS_NORMALIZE;
                }
                if dot_count == 1 || dot_count == 2 {
                    return NEEDS_NORMALIZE;
                }
            }
            dot_count = if c == b'.' { dot_count + 1 } else { 0 };
            prev_char = c;
        }
        if prev_char == b'/' || dot_count == 1 || dot_count == 2 {
            return NEEDS_NORMALIZE;
        }
        NORMALIZED
    }

    // Java: com/google/devtools/build/lib/vfs/UnixOsPathPolicy.java:54 UnixOsPathPolicy.needsToNormalizeSuffix
    fn needs_to_normalize_suffix(&self, normalized_suffix: &str) -> i32 {
        // We already know that normalizedSuffix is normalized, so we only need to check the start
        // of the string. The only way there can be a non-normalized path is if it starts with "..".
        if normalized_suffix.starts_with("..") {
            NEEDS_NORMALIZE
        } else {
            NORMALIZED
        }
    }

    // Java: com/google/devtools/build/lib/vfs/UnixOsPathPolicy.java:62 UnixOsPathPolicy.normalize
    fn normalize(&self, path: &str, normalization_level: i32) -> String {
        if normalization_level == NORMALIZED {
            return path.to_owned();
        }
        if path.is_empty() {
            return path.to_owned();
        }
        let is_absolute = path.as_bytes()[0] == b'/';
        let mut sb = String::with_capacity(path.len());
        if is_absolute {
            sb.push('/');
        }
        let mut segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let segment_count = remove_relative_paths(&mut segments, 0, is_absolute);
        for segment in segments.iter().take(segment_count) {
            sb.push_str(segment);
            sb.push('/');
        }
        if segment_count > 0 {
            sb.pop();
        }
        sb
    }

    // Java: com/google/devtools/build/lib/vfs/UnixOsPathPolicy.java:87 UnixOsPathPolicy.getDriveStrLength
    fn get_drive_str_length(&self, path: &str) -> usize {
        if path.is_empty() {
            return 0;
        }
        if path.as_bytes()[0] == b'/' { 1 } else { 0 }
    }

    // Java: com/google/devtools/build/lib/vfs/UnixOsPathPolicy.java:95 UnixOsPathPolicy.isSeparator
    fn is_separator(&self, c: u8) -> bool {
        c == b'/'
    }

    // Java: com/google/devtools/build/lib/vfs/UnixOsPathPolicy.java:100 UnixOsPathPolicy.additionalSeparator
    fn additional_separator(&self) -> u8 {
        0
    }

    // Java: com/google/devtools/build/lib/vfs/UnixOsPathPolicy.java:105 UnixOsPathPolicy.postProcessPathStringForExecution
    fn post_process_path_string_for_execution(&self, callable_path_string: &str) -> String {
        callable_path_string.to_owned()
    }
}

/// `OsPathPolicy.getFilePathOs(os)`: the Unix policy for every OS but Windows (Java's comment:
/// "We *should* use a case-insensitive policy for OS.DARWIN, but we currently don't handle this");
/// for Windows, `WindowsOsPathPolicy.CROSS_PLATFORM_INSTANCE`, since the host is never Windows
/// (`os == OS.getCurrent()` is false).
// Java: com/google/devtools/build/lib/vfs/OsPathPolicy.java:77 OsPathPolicy.getFilePathOs
pub fn get_file_path_os(windows: bool) -> &'static dyn OsPathPolicy {
    if !windows {
        return &HOST_POLICY;
    }
    &WINDOWS_CROSS_PLATFORM_INSTANCE
}

/// `OsPathPolicy.of(os)`: `WindowsOsPathPolicy.INSTANCE` for a Windows OS, else the Unix policy
/// (`HOST_POLICY` is `UnixOsPathPolicy.INSTANCE` on this host).
// Java: com/google/devtools/build/lib/vfs/OsPathPolicy.java:66 OsPathPolicy.of
pub fn of(windows: bool) -> &'static dyn OsPathPolicy {
    if windows {
        &WINDOWS_INSTANCE
    } else {
        &HOST_POLICY
    }
}

/// `WindowsOsPathPolicy.NEEDS_SHORT_PATH_NORMALIZATION`.
// Java: com/google/devtools/build/lib/vfs/WindowsOsPathPolicy.java:32 WindowsOsPathPolicy.NEEDS_SHORT_PATH_NORMALIZATION
pub const NEEDS_SHORT_PATH_NORMALIZATION: i32 = NEEDS_NORMALIZE + 1;

/// How a Windows policy resolves 8.3 short path segments (`ShortPathResolver`).
// Java: com/google/devtools/build/lib/vfs/WindowsOsPathPolicy.java:39 WindowsOsPathPolicy.ShortPathResolver
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortPathResolver {
    /// `DefaultShortPathResolver`: `WindowsPathOperations.getLongPath` on a Windows host, the path
    /// itself on any other host. Blaze's host is never Windows, so the path itself.
    // PORT: skipped, Windows only: the Windows-host branch, `WindowsPathOperations.getLongPath` (a
    // JNI call; WindowsOsPathPolicy.java:50-54).
    Default,
    /// `CrossPlatformShortPathResolver`: the path itself (short paths can only be resolved on a
    /// Windows host).
    CrossPlatform,
}

impl ShortPathResolver {
    // Java: com/google/devtools/build/lib/vfs/WindowsOsPathPolicy.java:45 WindowsOsPathPolicy.DefaultShortPathResolver.resolveShortPath
    // Java: com/google/devtools/build/lib/vfs/WindowsOsPathPolicy.java:60 WindowsOsPathPolicy.CrossPlatformShortPathResolver.resolveShortPath
    fn resolve_short_path(self, path: &str) -> String {
        path.to_owned()
    }
}

/// `WindowsOsPathPolicy.INSTANCE`.
pub static WINDOWS_INSTANCE: WindowsOsPathPolicy = WindowsOsPathPolicy {
    short_path_resolver: ShortPathResolver::Default,
};
/// `WindowsOsPathPolicy.CROSS_PLATFORM_INSTANCE`.
pub static WINDOWS_CROSS_PLATFORM_INSTANCE: WindowsOsPathPolicy = WindowsOsPathPolicy {
    short_path_resolver: ShortPathResolver::CrossPlatform,
};

/// `WindowsPathOperations.isShortPath(segment)`: whether a segment could be a Windows 8.3 short
/// path: `segment.length() <= 12`, it matches `^(.{1,6})~([0-9]{1,6})(\..{0,3}){0,1}` as a whole,
/// and the first match's groups 1 and 2 are shorter than 8 together. The groups are those of
/// the first match in the regex's backtracking order (greedy groups, longest first).
// Java: com/google/devtools/build/lib/windows/WindowsPathOperations.java:45 WindowsPathOperations.isShortPath
pub fn is_short_path(segment: &str) -> bool {
    // Java counts UTF-16 units; `.` matches any char but a line terminator.
    let chars: Vec<char> = segment.chars().collect();
    if segment.encode_utf16().count() > 12 {
        return false;
    }
    let dot_ok = |c: char| !matches!(c, '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}');
    for g1 in (1..=6usize).rev() {
        if g1 >= chars.len() || chars[g1] != '~' || !chars[..g1].iter().all(|&c| dot_ok(c)) {
            continue;
        }
        let digits_end = (g1 + 1..chars.len())
            .take_while(|&i| chars[i].is_ascii_digit())
            .count();
        for g2 in (1..=digits_end.min(6)).rev() {
            let rest = &chars[g1 + 1 + g2..];
            // (\..{0,3}){0,1} and the end of the input.
            let rest_ok = rest.is_empty()
                || (rest[0] == '.' && rest.len() <= 4 && rest[1..].iter().all(|&c| dot_ok(c)));
            if rest_ok {
                return g1 + g2 < 8;
            }
        }
    }
    false
}

/// The Windows path policy (Java `WindowsOsPathPolicy`): `/` and `\` are separators, a drive
/// letter with `:/` makes a path absolute (the letter upper-cased), and 8.3 short path segments
/// are resolved by the policy's [`ShortPathResolver`].
// Java: com/google/devtools/build/lib/vfs/WindowsOsPathPolicy.java:24 WindowsOsPathPolicy
#[derive(Debug, Clone, Copy)]
pub struct WindowsOsPathPolicy {
    short_path_resolver: ShortPathResolver,
}

impl WindowsOsPathPolicy {
    // Java: com/google/devtools/build/lib/vfs/WindowsOsPathPolicy.java:73 WindowsOsPathPolicy.<init>
    pub const fn new(short_path_resolver: ShortPathResolver) -> Self {
        WindowsOsPathPolicy {
            short_path_resolver,
        }
    }

    // Java: com/google/devtools/build/lib/vfs/WindowsOsPathPolicy.java:187 WindowsOsPathPolicy.isDriveLetter
    fn is_drive_letter(c: u8) -> bool {
        c.is_ascii_alphabetic()
    }
}

impl OsPathPolicy for WindowsOsPathPolicy {
    // Java: com/google/devtools/build/lib/vfs/WindowsOsPathPolicy.java:78 WindowsOsPathPolicy.needsToNormalize
    fn needs_to_normalize(&self, path: &str) -> i32 {
        let bytes = path.as_bytes();
        let n = bytes.len();
        let mut normalization_level = NORMALIZED;
        let mut dot_count = 0;
        let mut prev_char: u8 = 0;
        let mut segment_begin_index = 0; // The start index of the current path index
        let mut segment_has_short_path_char = false; // Triggers more expensive short path test
        for (i, &c) in bytes.iter().enumerate() {
            if self.is_separator(c) {
                if c == b'\\' {
                    normalization_level = normalization_level.max(NEEDS_NORMALIZE);
                }
                // No need to check for '\\' here because that already causes normalization
                if prev_char == b'/' {
                    normalization_level = normalization_level.max(NEEDS_NORMALIZE);
                }
                if dot_count == 1 || dot_count == 2 {
                    normalization_level = normalization_level.max(NEEDS_NORMALIZE);
                }
                if segment_has_short_path_char && is_short_path(&path[segment_begin_index..i]) {
                    normalization_level = normalization_level.max(NEEDS_SHORT_PATH_NORMALIZATION);
                }
                segment_begin_index = i + 1;
                segment_has_short_path_char = false;
            } else if c == b'~' {
                // This path segment might be a Windows short path segment
                segment_has_short_path_char = true;
            }
            dot_count = if c == b'.' { dot_count + 1 } else { 0 };
            prev_char = c;
        }
        if segment_has_short_path_char && is_short_path(&path[segment_begin_index..]) {
            normalization_level = normalization_level.max(NEEDS_SHORT_PATH_NORMALIZATION);
        }
        if (n > 1 && self.is_separator(prev_char)) || dot_count == 1 || dot_count == 2 {
            normalization_level = normalization_level.max(NEEDS_NORMALIZE);
        }
        normalization_level
    }

    // Java: com/google/devtools/build/lib/vfs/WindowsOsPathPolicy.java:124 WindowsOsPathPolicy.needsToNormalizeSuffix
    fn needs_to_normalize_suffix(&self, normalized_suffix: &str) -> i32 {
        // On Windows, all bets are off because of short paths, so we have to check the entire
        // string
        self.needs_to_normalize(normalized_suffix)
    }

    // Java: com/google/devtools/build/lib/vfs/WindowsOsPathPolicy.java:130 WindowsOsPathPolicy.normalize
    fn normalize(&self, path: &str, normalization_level: i32) -> String {
        if normalization_level == NORMALIZED {
            return path.to_owned();
        }
        let resolved;
        let path = if normalization_level == NEEDS_SHORT_PATH_NORMALIZATION {
            resolved = self.short_path_resolver.resolve_short_path(path);
            resolved.as_str()
        } else {
            path
        };
        // WINDOWS_PATH_SPLITTER: Splitter.onPattern("[\\\\/]+").omitEmptyStrings()
        let mut segments: Vec<&str> = path.split(['/', '\\']).filter(|s| !s.is_empty()).collect();
        let drive_str_length = self.get_drive_str_length(path);
        let is_absolute = drive_str_length > 0;
        let segment_skip_count = if is_absolute && drive_str_length > 1 {
            1
        } else {
            0
        };

        let mut sb = String::with_capacity(path.len());
        if is_absolute {
            let c = path.as_bytes()[0];
            if self.is_separator(c) {
                sb.push('/');
            } else {
                // Character.toUpperCase of a drive letter (ASCII).
                sb.push(c.to_ascii_uppercase() as char);
                sb.push_str(":/");
            }
        }
        let segment_count = remove_relative_paths(&mut segments, segment_skip_count, is_absolute);
        for segment in &segments[..segment_count] {
            sb.push_str(segment);
            sb.push('/');
        }
        if segment_count > 0 {
            sb.pop();
        }
        sb
    }

    // Java: com/google/devtools/build/lib/vfs/WindowsOsPathPolicy.java:167 WindowsOsPathPolicy.getDriveStrLength
    fn get_drive_str_length(&self, path: &str) -> usize {
        let bytes = path.as_bytes();
        let n = bytes.len();
        if n == 0 {
            return 0;
        }
        let c0 = bytes[0];
        if self.is_separator(c0) {
            return 1;
        }
        if n < 3 {
            return 0;
        }
        let c1 = bytes[1];
        let c2 = bytes[2];
        if Self::is_drive_letter(c0) && c1 == b':' && self.is_separator(c2) {
            return 3;
        }
        0
    }

    // Java: com/google/devtools/build/lib/vfs/WindowsOsPathPolicy.java:192 WindowsOsPathPolicy.isSeparator
    fn is_separator(&self, c: u8) -> bool {
        c == b'/' || c == b'\\'
    }

    // Java: com/google/devtools/build/lib/vfs/WindowsOsPathPolicy.java:197 WindowsOsPathPolicy.additionalSeparator
    fn additional_separator(&self) -> u8 {
        b'\\'
    }

    // Java: com/google/devtools/build/lib/vfs/WindowsOsPathPolicy.java:202 WindowsOsPathPolicy.postProcessPathStringForExecution
    fn post_process_path_string_for_execution(&self, callable_path_string: &str) -> String {
        // On Windows, .bat scripts (and possibly others) cannot be executed with forward slashes
        // in the path. Since backslashes are the standard path separator on Windows, we replace
        // all forward slashes with backslashes instead of trying to enumerate these special
        // cases.
        callable_path_string.replace('/', "\\")
    }
}
