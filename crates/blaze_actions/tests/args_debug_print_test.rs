//! `print()` of an `Args` object: Java's `Args.debugPrint` (the arguments of its command line,
//! joined by spaces), not its `repr`.
//!
//! Java: com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java
//! testPrintArgs.

use std::sync::Arc;

/// A test global standing in for `ctx.actions.args()`.
#[starlark::starlark_module]
fn test_natives(builder: &mut starlark::environment::GlobalsBuilder) {
    fn make_args<'v>(
        eval: &mut starlark::eval::Evaluator<'v, '_, '_>,
    ) -> starlark::Result<starlark::values::Value<'v>> {
        let semantics = blaze_starlark::thread::ThreadContext::get(eval)?
            .semantics
            .clone();
        Ok(blaze_actions::analysis::starlark::args::new_args(
            eval.heap(),
            semantics,
        ))
    }
}

/// Executes `code` in a .bzl module and returns the messages of its `print` calls.
fn print_messages(code: &str) -> Vec<String> {
    let semantics = Arc::new(blaze_starlark::StarlarkSemantics::default());
    let globals = blaze_starlark::env::universe_builder(&semantics)
        .with(blaze_starlark::depset::register_depset)
        .with(test_natives)
        .build();
    let compiled = blaze_starlark::eval::compile(
        blaze_starlark::FileKind::Bzl,
        "/workspace/foo/test.bzl",
        code.to_owned(),
    )
    .unwrap();
    let events = Arc::new(blaze_starlark::thread::CollectingEvents::default());
    let ctx = blaze_starlark::thread::ThreadContext::new(
        blaze_starlark::thread::Phase::BzlLoad,
        semantics,
        events.clone(),
    );
    blaze_starlark::eval::exec_module(
        compiled,
        &globals,
        &blaze_starlark::loader::LoadMap::new(),
        &ctx,
        &blaze_starlark::eval::EvalOptions::default(),
    )
    .unwrap();
    events
        .take()
        .into_iter()
        .filter(|e| e.kind == "DEBUG")
        .map(|e| e.message)
        .collect()
}

// Java: StarlarkRuleImplementationFunctionsTest.testPrintArgs
#[test]
fn test_print_args() {
    let messages = print_messages(
        "def f():\n    args = make_args()\n    args.add_all(['--foo', '--bar'])\n    print(args)\n    print(repr(args))\n    print(str(args))\nf()\n",
    );
    assert_eq!(
        messages,
        vec![
            "--foo --bar".to_owned(),
            "context.args() object".to_owned(),
            // str() is repr() (Args overrides only repr and debugPrint).
            "context.args() object".to_owned(),
        ]
    );
}

/// A value other than a string, File, Label or root is expanded by its Java `toString`, a
/// formatted value by its format.
#[test]
fn print_args_with_non_string_values() {
    let messages = print_messages(
        "def f():\n    args = make_args()\n    args.add('--n', 3)\n    args.add(True)\n    args.add('x', format = '-D%s')\n    args.add_joined([1, 2], join_with = ',')\n    print(args)\nf()\n",
    );
    assert_eq!(messages, vec!["--n 3 true -Dx 1,2".to_owned()]);
}
