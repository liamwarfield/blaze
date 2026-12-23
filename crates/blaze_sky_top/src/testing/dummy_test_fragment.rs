//! A fragment with test options (Java `analysis/util/DummyTestFragment.java`).

use std::any::Any;
use std::fmt;
use std::sync::Arc;

use blaze_build_config::build_options::BuildOptions;
use blaze_build_config::fragment::{
    Fragment, FragmentClass, FragmentClassInfo, InvalidConfigurationException,
};
use blaze_build_config::fragment_options_class::{FragmentOptionsClass, FragmentOptionsClassInfo};
use blaze_cmdline::Label;
use blaze_optdefs::fragment::FragmentOptions;
use blaze_optdefs::fragment::converters::EmptyToNullLabelConverter;
use blaze_options::converter::non_null;
use blaze_options::{
    CommaSeparatedOptionListConverter, ConversionContext, Converter, EnvVar, EnvVarsConverter,
    Foreign, OptionScalar, OptionsParsingException, Value, option_field_type, options,
};

/// `DummyTestFragment.class`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/DummyTestFragment.java:48 DummyTestFragment
pub static DUMMY_TEST_FRAGMENT: FragmentClassInfo = FragmentClassInfo {
    java_name: "com.google.devtools.build.lib.analysis.util.DummyTestFragment",
    starlark_name: None,
    // @RequiresOptions(options = {DummyTestFragment.DummyTestOptions.class})
    required_options: || vec![&DUMMY_TEST_OPTIONS],
    requires_starlark_options: false,
    constructor: create,
};

fn create(options: &BuildOptions) -> Result<Arc<dyn Fragment>, InvalidConfigurationException> {
    let fragment: Arc<dyn Fragment> = Arc::new(DummyTestFragment::new(options));
    Ok(fragment)
}

/// A fragment with test options; it holds nothing.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/DummyTestFragment.java:48 DummyTestFragment
#[derive(Debug)]
pub struct DummyTestFragment;

impl DummyTestFragment {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/DummyTestFragment.java:49 DummyTestFragment.<init>
    pub fn new(_build_options: &BuildOptions) -> DummyTestFragment {
        DummyTestFragment
    }
}

impl Fragment for DummyTestFragment {
    fn fragment_class(&self) -> FragmentClass {
        &DUMMY_TEST_FRAGMENT
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// `DummyTestFragment.DummyTestOptions.class`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/DummyTestFragment.java:52 DummyTestFragment.DummyTestOptions
pub static DUMMY_TEST_OPTIONS: FragmentOptionsClassInfo =
    FragmentOptionsClassInfo::of::<DummyTestOptions>(
        "com.google.devtools.build.lib.analysis.util.DummyTestFragment$DummyTestOptions",
    );

/// `DUMMY_TEST_OPTIONS` as a registry handle.
pub fn dummy_test_options() -> FragmentOptionsClass {
    &DUMMY_TEST_OPTIONS
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/DummyTestFragment.java:52 DummyTestFragment.DummyTestOptions
options! {
    /// The options of [`DummyTestFragment`].
    pub struct DummyTestOptions {
        #[option(
            name = "nullable_option",
            converter = EmptyToNullLabelConverter,
            default_value = "",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            help = "An option that is sometimes set to null.",
        )]
        pub nullable: Option<Foreign<Label>>,

        #[option(
            name = "foo",
            default_value = "",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            help = "A regular string-typed option",
        )]
        pub foo: String,

        #[option(
            name = "internal foo",
            default_value = "",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            metadata_tags = [INTERNAL],
            help = "A string-typed option that cannot be set on the commandline",
        )]
        pub internal_foo: String,

        #[option(
            name = "bar",
            default_value = "",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            help = "A regular string-typed option",
        )]
        pub bar: String,

        #[option(
            name = "bazes",
            default_value = "null",
            allow_multiple = true,
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            help = "A regular string-typed option",
        )]
        pub bazes: Vec<String>,

        #[option(
            name = "bool",
            default_value = "false",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            help = "A regular bool-typed option",
        )]
        pub bool: bool,

        #[option(
            name = "unreadable_by_starlark",
            default_value = "anything",
            converter = UnreadableStringBoxConverter,
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            help = "This cannot be used as an input to a Starlark transition",
        )]
        pub unreadable_by_starlark: UnreadableStringBox,

        #[option(
            name = "allow_multiple_with_env_vars_converter",
            default_value = "null",
            allow_multiple = true,
            converter = EnvVarsConverter,
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            help = "allowMultiple flag with EnvVarsConverter",
        )]
        pub allow_multiple_with_env_vars_converter: Vec<EnvVar>,

        #[option(
            name = "allow_multiple_with_list_converter",
            default_value = "null",
            allow_multiple = true,
            converter = CommaSeparatedOptionListConverter,
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            help = "allowMultiple flag where the converter returns a list",
        )]
        pub allow_multiple_with_list_converter: Vec<String>,
    }
}

impl FragmentOptions for DummyTestOptions {}

/// A string that is not readable by Starlark (Java `DummyTestOptions.UnreadableStringBox`, a
/// record).
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/DummyTestFragment.java:134 DummyTestFragment.DummyTestOptions.UnreadableStringBox
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UnreadableStringBox {
    pub value: String,
}

impl UnreadableStringBox {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/DummyTestFragment.java:139 DummyTestFragment.DummyTestOptions.UnreadableStringBox.create
    pub fn create(value: &str) -> UnreadableStringBox {
        UnreadableStringBox {
            value: value.to_owned(),
        }
    }
}

impl fmt::Display for UnreadableStringBox {
    /// Java's record `toString`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "UnreadableStringBox[value={}]", self.value)
    }
}

impl OptionScalar for UnreadableStringBox {
    fn java_to_string(&self) -> String {
        self.to_string()
    }
}

option_field_type!(
    UnreadableStringBox,
    "com.google.devtools.build.lib.analysis.util.DummyTestFragment$DummyTestOptions$UnreadableStringBox",
    raw = UnreadableStringBox::create("")
);

/// Converts to [`UnreadableStringBox`].
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/DummyTestFragment.java:144 DummyTestFragment.DummyTestOptions.UnreadableStringBoxConverter
#[derive(Clone, Copy, Debug, Default)]
pub struct UnreadableStringBoxConverter;

impl Converter for UnreadableStringBoxConverter {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/DummyTestFragment.java:146 DummyTestFragment.DummyTestOptions.UnreadableStringBoxConverter.convert
    fn convert(
        &self,
        input: Option<&str>,
        _conversion_context: Option<&ConversionContext>,
    ) -> Result<Option<Value>, OptionsParsingException> {
        Ok(Some(Value::new(UnreadableStringBox::create(non_null(
            input,
        )))))
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/DummyTestFragment.java:152 DummyTestFragment.DummyTestOptions.UnreadableStringBoxConverter.getTypeDescription
    fn get_type_description(&self) -> String {
        "a string that is not readable by Starlark".to_owned()
    }
}
