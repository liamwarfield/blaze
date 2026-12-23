//! Ports of
//! `src/test/java/com/google/devtools/build/lib/analysis/stringtemplate/TemplateExpanderTest.java`.

use std::collections::HashMap;

use blaze_analysis::rule::stringtemplate::{
    Expansion, ExpansionException, TemplateContext, TemplateExpander,
};
use indexmap::IndexSet;

// Java: src/test/java/com/google/devtools/build/lib/analysis/stringtemplate/TemplateExpanderTest.java:34 TemplateExpanderTest.TemplateContextImpl
#[derive(Default)]
struct TemplateContextImpl {
    vars: HashMap<String, String>,
    functions: HashMap<String, Box<dyn Fn(&str) -> String>>,
}

impl TemplateContextImpl {
    fn var(&mut self, name: &str, value: &str) {
        self.vars.insert(name.to_owned(), value.to_owned());
    }
}

impl TemplateContext for TemplateContextImpl {
    fn lookup_variable(&self, name: &str) -> Result<String, ExpansionException> {
        // Not a Make variable. Let the shell handle the expansion.
        if name.starts_with('$') {
            return Ok(name.to_owned());
        }
        match self.vars.get(name) {
            Some(value) => Ok(value.clone()),
            None => Err(ExpansionException(format!("$({name}) not defined"))),
        }
    }

    fn lookup_function(&self, name: &str, param: &str) -> Result<String, ExpansionException> {
        match self.functions.get(name) {
            Some(function) => Ok(function(param)),
            None => Err(ExpansionException(format!("$({name}) not defined"))),
        }
    }
}

/// `Expansion.create(expansion, ImmutableSet.of(variables...))`.
fn expansion(expansion: &str, looked_up_variables: &[&str]) -> Expansion {
    Expansion {
        expansion: expansion.to_owned(),
        looked_up_variables: looked_up_variables
            .iter()
            .map(|v| (*v).to_owned())
            .collect::<IndexSet<String>>(),
    }
}

fn expand(context: &TemplateContextImpl, value: &str) -> Expansion {
    TemplateExpander::expand(value, context)
        .unwrap_or_else(|e| panic!("ExpansionException for {value}: {}", e.0))
}

fn expand_single_variable(context: &TemplateContextImpl, value: &str) -> Option<String> {
    TemplateExpander::expand_single_variable(value, context)
        .unwrap_or_else(|e| panic!("ExpansionException for {value}: {}", e.0))
}

fn expansion_failure(context: &TemplateContextImpl, cmd: &str) -> ExpansionException {
    match TemplateExpander::expand(cmd, context) {
        Ok(_) => panic!("Expansion of {cmd} didn't fail as expected"),
        Err(e) => e,
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/stringtemplate/TemplateExpanderTest.java:87 TemplateExpanderTest.testVariableExpansion
#[test]
fn test_variable_expansion() {
    let mut context = TemplateContextImpl::default();
    context.var("SRCS", "src1 src2");
    context.var("<", "src1");
    context.var("OUTS", "out1 out2");
    context.var("@", "out1");
    context.var("^", "src1 src2 dep1 dep2");
    context.var("@D", "outdir");
    context.var("BINDIR", "bindir");
    context.var("CUSTOMVAR", "custom val");

    assert_eq!(
        expand(&context, "$(SRCS)"),
        expansion("src1 src2", &["SRCS"])
    );
    assert_eq!(expand(&context, "$<"), expansion("src1", &["<"]));
    assert_eq!(
        expand(&context, "$(OUTS)"),
        expansion("out1 out2", &["OUTS"])
    );
    assert_eq!(expand(&context, "$(@)"), expansion("out1", &["@"]));
    assert_eq!(expand(&context, "$@"), expansion("out1", &["@"]));
    assert_eq!(expand(&context, "$@,"), expansion("out1,", &["@"]));
    assert_eq!(
        expand(&context, "$(CUSTOMVAR)"),
        expansion("custom val", &["CUSTOMVAR"])
    );

    assert_eq!(
        expand(&context, "$(SRCS) $(OUTS)"),
        expansion("src1 src2 out1 out2", &["SRCS", "OUTS"])
    );

    assert_eq!(expand(&context, "cmd"), expansion("cmd", &[]));
    assert_eq!(
        expand(&context, "cmd $(SRCS),"),
        expansion("cmd src1 src2,", &["SRCS"])
    );
    assert_eq!(
        expand(&context, "label1 $(SRCS),"),
        expansion("label1 src1 src2,", &["SRCS"])
    );
    assert_eq!(
        expand(&context, ":label1 $(SRCS),"),
        expansion(":label1 src1 src2,", &["SRCS"])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/stringtemplate/TemplateExpanderTest.java:119 TemplateExpanderTest.testUndefinedVariableExpansion
#[test]
fn test_undefined_variable_expansion() {
    let context = TemplateContextImpl::default();
    assert_eq!(
        expansion_failure(&context, "$(foo)").0,
        "$(foo) not defined"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/stringtemplate/TemplateExpanderTest.java:125 TemplateExpanderTest.testFunctionExpansion
#[test]
fn test_function_expansion() {
    let mut context = TemplateContextImpl::default();
    context
        .functions
        .insert("foo".to_owned(), Box::new(|p| format!("FOO({p})")));
    context.var("bar", "bar");

    assert_eq!(
        expand(&context, "$(foo baz)"),
        expansion("FOO(baz)", &["foo"])
    );
    assert_eq!(
        expand(&context, "$(bar) $(foo baz)"),
        expansion("bar FOO(baz)", &["bar", "foo"])
    );
    assert_eq!(
        expand(&context, "xyz$(foo baz)zyx"),
        expansion("xyzFOO(baz)zyx", &["foo"])
    );
}

/// The anonymous context of `testFunctionExpansionThrows`: every lookup fails.
struct ThrowingContext;

impl TemplateContext for ThrowingContext {
    fn lookup_variable(&self, name: &str) -> Result<String, ExpansionException> {
        Err(ExpansionException(name.to_owned()))
    }

    fn lookup_function(&self, name: &str, param: &str) -> Result<String, ExpansionException> {
        Err(ExpansionException(format!("{name}({param})")))
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/stringtemplate/TemplateExpanderTest.java:138 TemplateExpanderTest.testFunctionExpansionThrows
#[test]
fn test_function_expansion_throws() {
    let e = TemplateExpander::expand("$(foo baz)", &ThrowingContext)
        .expect_err("expected ExpansionException");
    assert_eq!(e.0, "foo(baz)");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/stringtemplate/TemplateExpanderTest.java:161 TemplateExpanderTest.testUndefinedFunctionExpansion
#[test]
fn test_undefined_function_expansion() {
    let context = TemplateContextImpl::default();
    // Note: $(location x) is considered an undefined variable;
    assert_eq!(
        expansion_failure(&context, "$(location label1), $(SRCS),").0,
        "$(location) not defined"
    );
    assert_eq!(
        expansion_failure(&context, "$(basename file)").0,
        "$(basename) not defined"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/stringtemplate/TemplateExpanderTest.java:170 TemplateExpanderTest.testRecursiveExpansion
#[test]
fn test_recursive_expansion() {
    let mut context = TemplateContextImpl::default();
    // Expansion is recursive: $(recursive) -> $(SRCS) -> "src1 src2"
    context.var("SRCS", "src1 src2");
    context.var("recursive", "$(SRCS)");
    assert_eq!(
        expand(&context, "$(recursive)"),
        expansion("src1 src2", &["recursive", "SRCS"])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/stringtemplate/TemplateExpanderTest.java:179 TemplateExpanderTest.testRecursiveExpansionDoesNotSpanExpansionBoundaries
#[test]
fn test_recursive_expansion_does_not_span_expansion_boundaries() {
    let mut context = TemplateContextImpl::default();
    // Recursion does not span expansion boundaries:
    // $(recur2a)$(recur2b) --> "$" + "(SRCS)"  --/--> "src1 src2"
    context.var("SRCS", "src1 src2");
    context.var("recur2a", "$$");
    context.var("recur2b", "(SRCS)");
    assert_eq!(
        expand(&context, "$(recur2a)$(recur2b)"),
        expansion("$(SRCS)", &["recur2a", "recur2b"])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/stringtemplate/TemplateExpanderTest.java:190 TemplateExpanderTest.testSelfInfiniteExpansionFailsGracefully
#[test]
fn test_self_infinite_expansion_fails_gracefully() {
    let mut context = TemplateContextImpl::default();
    context.var("infinite", "$(infinite)");
    assert_eq!(
        expansion_failure(&context, "$(infinite)").0,
        "potentially unbounded recursion during expansion of '$(infinite)'"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/stringtemplate/TemplateExpanderTest.java:197 TemplateExpanderTest.testMutuallyInfiniteExpansionFailsGracefully
#[test]
fn test_mutually_infinite_expansion_fails_gracefully() {
    let mut context = TemplateContextImpl::default();
    context.var("black", "$(white)");
    context.var("white", "$(black)");
    assert_eq!(
        expansion_failure(&context, "$(white) is the new $(black)").0,
        "potentially unbounded recursion during expansion of '$(black)'"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/stringtemplate/TemplateExpanderTest.java:205 TemplateExpanderTest.testErrors
#[test]
fn test_errors() {
    let context = TemplateContextImpl::default();
    assert_eq!(
        expansion_failure(&context, "$(SRCS").0,
        "unterminated variable reference"
    );
    assert_eq!(expansion_failure(&context, "$").0, "unterminated $");

    let suffix = "instead for \"Make\" variables, or escape the '$' as '$$' if you intended \
                  this for the shell";
    assert_eq!(
        expansion_failure(&context, "for file in a b c;do echo $file;done").0,
        format!("'$file' syntax is not supported; use '$(file)' {suffix}")
    );
    assert_eq!(
        expansion_failure(&context, "${file%:.*8}").0,
        format!("'${{file%:.*8}}' syntax is not supported; use '$(file%:.*8)' {suffix}")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/stringtemplate/TemplateExpanderTest.java:219 TemplateExpanderTest.testDollarDollar
#[test]
fn test_dollar_dollar() {
    let context = TemplateContextImpl::default();
    assert_eq!(
        expand(&context, "for file in a b c;do echo $$file;done"),
        expansion("for file in a b c;do echo $file;done", &[])
    );
    assert_eq!(
        expand(&context, "$${file%:.*8}"),
        expansion("${file%:.*8}", &[])
    );
    assert_eq!(
        expand(&context, "$$(basename file)"),
        expansion("$(basename file)", &[])
    );
}

// Regression test: check that the parameter is trimmed before expanding.
// Java: src/test/java/com/google/devtools/build/lib/analysis/stringtemplate/TemplateExpanderTest.java:230 TemplateExpanderTest.testFunctionExpansionIsTrimmed
#[test]
fn test_function_expansion_is_trimmed() {
    let mut context = TemplateContextImpl::default();
    context
        .functions
        .insert("foo".to_owned(), Box::new(|p| format!("FOO({p})")));
    assert_eq!(
        expand(&context, "$(foo  baz )"),
        expansion("FOO(baz)", &["foo"])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/stringtemplate/TemplateExpanderTest.java:237 TemplateExpanderTest.testExpandSingleVariable
#[test]
fn test_expand_single_variable() {
    let mut context = TemplateContextImpl::default();
    context.var("SINGLE", "val1 val2");
    assert_eq!(
        expand_single_variable(&context, "$(SINGLE)"),
        Some("val1 val2".to_owned())
    );
    assert_eq!(expand_single_variable(&context, "foo $(SINGLE)"), None);
}
