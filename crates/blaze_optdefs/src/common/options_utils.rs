//! `lib/util/OptionsUtils.java`: the option-list renderings and the path converters. The
//! converters' values are `blaze_options::Foreign<PathFragment>` (Java `PathFragment`).

use blaze_options::parsed::ParsedOptionRef;
use blaze_options::{
    ConversionContext, Converter, Foreign, OptionsParser, OptionsParsingException, Value,
    converter::non_null,
};
use blaze_shell::util::shell_escaper::ShellEscaper;
use blaze_vfs::PathFragment;

type ConvResult = Result<Option<Value>, OptionsParsingException>;

/// Returns a string representation of the non-hidden specified options; option values are
/// shell-escaped.
// Java: com/google/devtools/build/lib/util/OptionsUtils.java:36 OptionsUtils.asShellEscapedString
pub fn as_shell_escaped_string(options_list: impl IntoIterator<Item = ParsedOptionRef>) -> String {
    let mut result = String::new();
    for option in options_list {
        if option.is_hidden() {
            continue;
        }
        if !result.is_empty() {
            result.push(' ');
        }
        result.push_str(&option.get_canonical_form_with_value_escaper(ShellEscaper::escape_string));
    }
    result
}

/// Returns a string representation of the non-hidden explicitly or implicitly specified options;
/// option values are shell-escaped.
// Java: com/google/devtools/build/lib/util/OptionsUtils.java:54 OptionsUtils.asShellEscapedString
pub fn as_shell_escaped_string_of_result(options: &OptionsParser) -> String {
    as_shell_escaped_string(options.as_complete_list_of_parsed_options())
}

/// Return a representation of the non-hidden specified options, as a list of string. No
/// escaping is done.
// Java: com/google/devtools/build/lib/util/OptionsUtils.java:62 OptionsUtils.asArgumentList
pub fn as_argument_list(options_list: impl IntoIterator<Item = ParsedOptionRef>) -> Vec<String> {
    options_list
        .into_iter()
        .filter(|option| !option.is_hidden())
        .map(|option| option.get_canonical_form())
        .collect()
}

/// Return a representation of the non-hidden specified options, as a list of string. No
/// escaping is done.
// Java: com/google/devtools/build/lib/util/OptionsUtils.java:77 OptionsUtils.asArgumentList
pub fn as_argument_list_of_result(options: &OptionsParser) -> Vec<String> {
    as_argument_list(options.as_complete_list_of_parsed_options())
}

/// Returns a string representation of the non-hidden explicitly or implicitly specified options,
/// filtering out any sensitive options; option values are shell-escaped. (Java ignores
/// `options`.)
// Java: com/google/devtools/build/lib/util/OptionsUtils.java:85 OptionsUtils.asFilteredShellEscapedString
pub fn as_filtered_shell_escaped_string(
    _options: &OptionsParser,
    options_list: impl IntoIterator<Item = ParsedOptionRef>,
) -> String {
    as_shell_escaped_string(options_list)
}

/// [`as_filtered_shell_escaped_string`] of all of `options`' parsed options.
// Java: com/google/devtools/build/lib/util/OptionsUtils.java:94 OptionsUtils.asFilteredShellEscapedString
pub fn as_filtered_shell_escaped_string_of_result(options: &OptionsParser) -> String {
    as_filtered_shell_escaped_string(options, options.as_complete_list_of_parsed_options())
}

// Java: com/google/devtools/build/lib/util/OptionsUtils.java:98 OptionsUtils.PathFragmentConverter
/// Converter from String to PathFragment.
#[derive(Clone, Copy, Debug, Default)]
pub struct PathFragmentConverter;

impl PathFragmentConverter {
    // Java: com/google/devtools/build/lib/util/OptionsUtils.java:102 OptionsUtils.PathFragmentConverter.convert
    pub fn convert_path(&self, input: &str) -> PathFragment {
        convert_options_path_fragment(input)
    }
}

impl Converter for PathFragmentConverter {
    fn convert(&self, input: Option<&str>, _: Option<&ConversionContext>) -> ConvResult {
        // checkNotNull(input)
        let input = non_null(input);
        Ok(Some(Value::new(Foreign(self.convert_path(input)))))
    }
    // Java: com/google/devtools/build/lib/util/OptionsUtils.java:107 OptionsUtils.PathFragmentConverter.getTypeDescription
    fn get_type_description(&self) -> String {
        "a path".into()
    }
}

// Java: com/google/devtools/build/lib/util/OptionsUtils.java:113 OptionsUtils.EmptyToNullPathFragmentConverter
/// Converter from String to PathFragment. If the input is empty returns `null` instead.
#[derive(Clone, Copy, Debug, Default)]
pub struct EmptyToNullPathFragmentConverter;

impl Converter for EmptyToNullPathFragmentConverter {
    // Java: com/google/devtools/build/lib/util/OptionsUtils.java:117 OptionsUtils.EmptyToNullPathFragmentConverter.convert
    fn convert(&self, input: Option<&str>, _: Option<&ConversionContext>) -> ConvResult {
        let input = non_null(input);
        if input.is_empty() {
            return Ok(None);
        }
        Ok(Some(Value::new(Foreign(convert_options_path_fragment(
            input,
        )))))
    }
    // Java: com/google/devtools/build/lib/util/OptionsUtils.java:125 OptionsUtils.EmptyToNullPathFragmentConverter.getTypeDescription
    fn get_type_description(&self) -> String {
        "a path".into()
    }
}

// Java: com/google/devtools/build/lib/util/OptionsUtils.java:131 OptionsUtils.AbsolutePathFragmentConverter
/// Converter from String to PathFragment requiring the provided path to be absolute.
#[derive(Clone, Copy, Debug, Default)]
pub struct AbsolutePathFragmentConverter;

impl Converter for AbsolutePathFragmentConverter {
    // Java: com/google/devtools/build/lib/util/OptionsUtils.java:134 OptionsUtils.AbsolutePathFragmentConverter.convert
    fn convert(&self, input: Option<&str>, _: Option<&ConversionContext>) -> ConvResult {
        let input = non_null(input);
        let parsed = convert_options_path_fragment(input);
        if !parsed.is_absolute() {
            return Err(OptionsParsingException::new(format!(
                "Not an absolute path: '{}'",
                input
            )));
        }
        Ok(Some(Value::new(Foreign(parsed))))
    }
    // Java: com/google/devtools/build/lib/util/OptionsUtils.java:143 OptionsUtils.AbsolutePathFragmentConverter.getTypeDescription
    fn get_type_description(&self) -> String {
        "an absolute path".into()
    }
}

// Java: com/google/devtools/build/lib/util/OptionsUtils.java:149 OptionsUtils.PathFragmentListConverter
/// Converts from a colon-separated list of strings into a list of PathFragment instances.
#[derive(Clone, Copy, Debug, Default)]
pub struct PathFragmentListConverter;

impl PathFragmentListConverter {
    // Java: com/google/devtools/build/lib/util/OptionsUtils.java:153 OptionsUtils.PathFragmentListConverter.convert
    pub fn convert_list(&self, input: &str) -> Vec<PathFragment> {
        let mut result = Vec::new();
        // String.split(":") drops trailing empty strings; empty pieces are skipped anyway.
        for piece in input.split(':') {
            if !piece.is_empty() {
                result.push(convert_options_path_fragment(piece));
            }
        }
        result
    }
}

impl Converter for PathFragmentListConverter {
    fn convert(&self, input: Option<&str>, _: Option<&ConversionContext>) -> ConvResult {
        Ok(Some(Value::list_of(
            self.convert_list(non_null(input)).into_iter().map(Foreign),
        )))
    }
    // Java: com/google/devtools/build/lib/util/OptionsUtils.java:164 OptionsUtils.PathFragmentListConverter.getTypeDescription
    fn get_type_description(&self) -> String {
        "a colon-separated list of paths".into()
    }
}

// Java: com/google/devtools/build/lib/util/OptionsUtils.java:169 OptionsUtils.convertOptionsPathFragment
fn convert_options_path_fragment(path: &str) -> PathFragment {
    if !path.is_empty() && path.starts_with("~/") {
        // Java: path.replace("~", StandardSystemProperty.USER_HOME.value()), which replaces every
        // '~'.
        return PathFragment::create(&path.replace('~', &user_home()));
    }
    PathFragment::create(path)
}

/// `StandardSystemProperty.USER_HOME.value()`: the JVM's `user.home`, as an internal string (the
/// server decodes system properties with `sun.jnu.encoding`, ISO-8859-1).
///
/// A `-Duser.home=` flag of the server sets the property (server-5's JDK record on the oracle's
/// embedded JDK: with `-Duser.home=/sp-made-up-home` the JVM prints `user.home =
/// /sp-made-up-home`; `~/.cache/blaze/work/server-5/jdk-props/flags.out` sha256
/// a1862dedf0bf678ab0a46bd399566a1b957d1cb88ff03d9b7226348f73ca0841, summary
/// `~/.cache/blaze/work/server-5/jdk-props/summary.txt` sha256
/// ecb67479c559a46ca433a73986749f70fe42f02ebfc245a1f3d93037a9b5d43a), so the property map
/// ([`blaze_util::system_properties`]) is read first, on every call as `USER_HOME.value()` reads
/// it. Without the flag the reader supplies the JVM's own value, `jvm_default_user_home`.
pub fn user_home() -> String {
    blaze_util::system_properties::get("user.home").unwrap_or_else(jvm_default_user_home)
}

/// The JVM's own `user.home` when no flag sets it.
///
/// Java (JDK 25): java.base/unix/native/libjava/java_props_md.c GetJavaProperties: `pw_dir` of
/// `getpwuid(getuid())`; if that is missing, empty or one character long, a non-empty `$HOME`
/// instead; with neither, `pw_dir` if there is one, else "?".
///
/// For a user id without a passwd entry, the oracle's embedded JDK 25.0.2 gives "?" when HOME
/// is unset and HOME's value when it is set (user id 54321 in a user namespace:
/// `~/.cache/blaze/work/sweep-2/probe-user-name/user-name-output.txt` sha256
/// a51696d203998e0c64e93f0f981f728565ac394f110042ea26cf1a8e56e7e14c, lines `env=clean` and
/// `env=made-up`).
fn jvm_default_user_home() -> String {
    // SAFETY: getpwuid returns NULL or a pointer to a passwd entry valid until the next call;
    // pw_dir is copied out at once.
    let pw_dir: Option<Vec<u8>> = unsafe {
        let pwent = libc::getpwuid(libc::getuid());
        if pwent.is_null() || (*pwent).pw_dir.is_null() {
            None
        } else {
            Some(
                std::ffi::CStr::from_ptr((*pwent).pw_dir)
                    .to_bytes()
                    .to_vec(),
            )
        }
    };
    let home = match pw_dir {
        Some(dir) if dir.len() >= 2 => dir,
        pw_dir => {
            // No usable pw_dir (none, or under two bytes): a non-empty HOME wins; otherwise
            // pw_dir as it is, or "?" when there is none (the record's `env=clean` line).
            match std::env::var_os("HOME") {
                Some(env_home) if !env_home.is_empty() => {
                    std::os::unix::ffi::OsStrExt::as_bytes(env_home.as_os_str()).to_vec()
                }
                _ => pw_dir.unwrap_or_else(|| b"?".to_vec()),
            }
        }
    };
    blaze_util::string_encoding::latin1_decode(&home).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conv(c: &dyn Converter, s: &str) -> ConvResult {
        c.convert(Some(s), None)
    }

    #[test]
    fn path_fragment_converter_normalizes() {
        let v = conv(&PathFragmentConverter, "a//b/../c").unwrap().unwrap();
        assert_eq!(v.java_to_string(), "a/c");
    }

    #[test]
    fn empty_to_null_path_fragment_converter() {
        assert!(
            conv(&EmptyToNullPathFragmentConverter, "")
                .unwrap()
                .is_none()
        );
        let v = conv(&EmptyToNullPathFragmentConverter, "/x/y")
            .unwrap()
            .unwrap();
        assert_eq!(v.java_to_string(), "/x/y");
    }

    #[test]
    fn absolute_path_fragment_converter() {
        let e = conv(&AbsolutePathFragmentConverter, "rel/path").unwrap_err();
        assert_eq!(e.get_message(), "Not an absolute path: 'rel/path'");
        let v = conv(&AbsolutePathFragmentConverter, "/abs")
            .unwrap()
            .unwrap();
        assert_eq!(v.java_to_string(), "/abs");
    }

    #[test]
    fn empty_to_null() {
        assert!(
            EmptyToNullPathFragmentConverter
                .convert(Some(""), None)
                .unwrap()
                .is_none()
        );
        let v = PathFragmentConverter.convert(Some("a//b/"), None).unwrap();
        assert_eq!(v.unwrap().java_to_string(), "a/b");
    }

    // Java tests: src/test/java/com/google/devtools/build/lib/util/OptionsUtilsTest.java

    use blaze_options::{OptionsClass, PriorityCategory, options};

    options! {
        // Java: src/test/java/com/google/devtools/build/lib/util/OptionsUtilsTest.java OptionsUtilsTest.IntrospectionExample
        pub struct IntrospectionExample {
            #[option(name = "alpha", documentation_category = UNCATEGORIZED,
                     effect_tags = [NO_OP], default_value = "alpha")]
            pub alpha: String,
            #[option(name = "beta", documentation_category = UNCATEGORIZED,
                     effect_tags = [NO_OP], default_value = "beta")]
            pub beta: String,
            #[option(name = "gamma", documentation_category = UNDOCUMENTED,
                     effect_tags = [NO_OP], default_value = "gamma")]
            pub gamma: String,
            #[option(name = "delta", documentation_category = UNDOCUMENTED,
                     effect_tags = [NO_OP], default_value = "delta")]
            pub delta: String,
            #[option(name = "echo", metadata_tags = [HIDDEN], documentation_category = UNDOCUMENTED,
                     effect_tags = [NO_OP], default_value = "echo")]
            pub echo: String,
        }
    }

    options! {
        // Java: src/test/java/com/google/devtools/build/lib/util/OptionsUtilsTest.java OptionsUtilsTest.BooleanOpts
        pub struct BooleanOpts {
            #[option(name = "b_one", documentation_category = UNCATEGORIZED,
                     effect_tags = [NO_OP], default_value = "true")]
            pub b_one: bool,
            #[option(name = "b_two", documentation_category = UNCATEGORIZED,
                     effect_tags = [NO_OP], default_value = "false")]
            pub b_two: bool,
        }
    }

    fn parser(classes: &[&'static blaze_options::OptionsClassInfo]) -> OptionsParser {
        OptionsParser::builder()
            .options_classes(classes)
            .build()
            .unwrap()
    }

    fn command_line(parser: &mut OptionsParser, priority: PriorityCategory, args: &[&str]) {
        parser
            .parse_with_priority(priority, None, args.iter().map(|a| a.to_string()).collect())
            .unwrap();
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/OptionsUtilsTest.java OptionsUtilsTest.asStringOfExplicitOptions
    #[test]
    fn as_string_of_explicit_options() {
        let mut parser = parser(&[IntrospectionExample::class()]);
        parser
            .parse(&["--alpha=no", "--gamma=no", "--echo=no"])
            .unwrap();
        assert_eq!(
            as_shell_escaped_string_of_result(&parser),
            "--alpha=no --gamma=no"
        );
        assert_eq!(
            as_argument_list_of_result(&parser),
            ["--alpha=no", "--gamma=no"]
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/OptionsUtilsTest.java OptionsUtilsTest.asStringOfExplicitOptionsCorrectSortingByPriority
    #[test]
    fn as_string_of_explicit_options_correct_sorting_by_priority() {
        let mut parser = parser(&[IntrospectionExample::class()]);
        command_line(&mut parser, PriorityCategory::COMMAND_LINE, &["--alpha=no"]);
        command_line(
            &mut parser,
            PriorityCategory::COMPUTED_DEFAULT,
            &["--beta=no"],
        );
        assert_eq!(
            as_shell_escaped_string_of_result(&parser),
            "--beta=no --alpha=no"
        );
        assert_eq!(
            as_argument_list_of_result(&parser),
            ["--beta=no", "--alpha=no"]
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/OptionsUtilsTest.java OptionsUtilsTest.asStringOfExplicitOptionsWithBooleans
    #[test]
    fn as_string_of_explicit_options_with_booleans() {
        let mut parser = parser(&[BooleanOpts::class()]);
        command_line(
            &mut parser,
            PriorityCategory::COMMAND_LINE,
            &["--b_one", "--nob_two"],
        );
        assert_eq!(
            as_shell_escaped_string_of_result(&parser),
            "--b_one --nob_two"
        );
        assert_eq!(
            as_argument_list_of_result(&parser),
            ["--b_one", "--nob_two"]
        );

        let mut parser = parser_for_booleans();
        command_line(
            &mut parser,
            PriorityCategory::COMMAND_LINE,
            &["--b_one=true", "--b_two=0"],
        );
        let opts = parser.get_options::<BooleanOpts>().unwrap();
        assert!(opts.b_one);
        assert!(!opts.b_two);
        assert_eq!(
            as_shell_escaped_string_of_result(&parser),
            "--b_one --nob_two"
        );
        assert_eq!(
            as_argument_list_of_result(&parser),
            ["--b_one", "--nob_two"]
        );
    }

    fn parser_for_booleans() -> OptionsParser {
        parser(&[BooleanOpts::class()])
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/OptionsUtilsTest.java OptionsUtilsTest.asStringOfExplicitOptionsMultipleOptionsAreMultipleTimes
    #[test]
    fn as_string_of_explicit_options_multiple_options_are_multiple_times() {
        let mut parser = parser(&[IntrospectionExample::class()]);
        command_line(
            &mut parser,
            PriorityCategory::COMMAND_LINE,
            &["--alpha=one"],
        );
        command_line(
            &mut parser,
            PriorityCategory::COMMAND_LINE,
            &["--alpha=two"],
        );
        assert_eq!(
            as_shell_escaped_string_of_result(&parser),
            "--alpha=one --alpha=two"
        );
        assert_eq!(
            as_argument_list_of_result(&parser),
            ["--alpha=one", "--alpha=two"]
        );
    }

    fn convert_list(input: &str) -> Vec<PathFragment> {
        PathFragmentListConverter.convert_list(input)
    }

    fn convert_one(input: &str) -> PathFragment {
        PathFragmentConverter.convert_path(input)
    }

    fn fragment(s: &str) -> PathFragment {
        PathFragment::create(s)
    }

    #[test]
    fn empty_string_yields_empty_list() {
        assert!(convert_list("").is_empty());
    }

    #[test]
    fn lonely_dot_yields_lonely_dot() {
        assert_eq!(convert_list("."), vec![fragment(".")]);
    }

    #[test]
    fn converter_skips_empty_strings() {
        assert_eq!(
            convert_list("foo::bar:"),
            vec![fragment("foo"), fragment("bar")]
        );
    }

    #[test]
    fn multiple_paths() {
        let home = user_home();
        assert_eq!(
            convert_list("~/foo:foo:/bar/baz:.:/tmp/bang"),
            vec![
                fragment(&format!("{}/foo", home)),
                fragment("foo"),
                fragment("/bar/baz"),
                fragment("."),
                fragment("/tmp/bang"),
            ]
        );
    }

    #[test]
    fn single_path() {
        assert_eq!(convert_one("foo"), fragment("foo"));
        assert_eq!(convert_one("foo/bar/baz"), fragment("foo/bar/baz"));
        assert_eq!(
            convert_one("~/foo"),
            fragment(&format!("{}/foo", user_home()))
        );
    }

    #[test]
    fn absolute_path_fragment_converter_converts_absolute_path() {
        for path in ["/", "/dir/file"] {
            let v = conv(&AbsolutePathFragmentConverter, path).unwrap().unwrap();
            assert_eq!(
                v.get::<Foreign<PathFragment>>().0,
                PathFragment::create(path)
            );
        }
    }

    #[test]
    fn absolute_path_fragment_converter_fails_for_relative_path() {
        let e = conv(&AbsolutePathFragmentConverter, "relative/path").unwrap_err();
        assert_eq!(e.get_message(), "Not an absolute path: 'relative/path'");
    }
}
