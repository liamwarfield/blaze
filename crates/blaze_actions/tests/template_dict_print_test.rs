//! `print()` inside the `map_each` of a template dict's `add_joined` writes to the server's
//! standard error, as Java's default print handler does: TemplateDict.java:124
//! (`LazySubstitution.getValue` creates its thread without a print handler) and
//! StarlarkThread.java:366 (`defaultPrintHandler`, `System.err.println(thread.getCallerLocation()
//! + ": " + msg)`). Blaze dropped these prints until 2026-12-22.
//!
//! In its own test binary: the test patches `System.err` for the whole process.

use std::sync::Arc;

/// `ctx.actions.template_dict()` for the test.
#[starlark::starlark_module]
fn test_natives(builder: &mut starlark::environment::GlobalsBuilder) {
    fn make_template_dict<'v>(
        eval: &mut starlark::eval::Evaluator<'v, '_, '_>,
    ) -> starlark::Result<starlark::values::Value<'v>> {
        Ok(blaze_actions::analysis::starlark::template_dict::new_template_dict(eval.heap()))
    }
}

const CODE: &str = "\
def f(x):
    print(\"saw \" + x)
    return x

d = make_template_dict()
d.add_joined(\"%k%\", depset([\"a\", \"b\"]), map_each = f, join_with = \",\")
";

// Java: com/google/devtools/build/lib/analysis/starlark/TemplateDict.java:122 LazySubstitution.getValue
#[test]
fn print_in_map_each_goes_to_system_err() {
    let semantics = Arc::new(blaze_starlark::StarlarkSemantics::default());
    let globals = blaze_starlark::env::universe_builder(&semantics)
        .with(blaze_starlark::depset::register_depset)
        .with(test_natives)
        .build();
    let compiled = blaze_starlark::eval::compile(
        blaze_starlark::FileKind::Bzl,
        "/workspace/t.bzl",
        CODE.to_owned(),
    )
    .unwrap();
    let ctx = blaze_starlark::thread::ThreadContext::new(
        blaze_starlark::thread::Phase::BzlLoad,
        semantics,
        Arc::new(blaze_starlark::thread::CollectingEvents::default()),
    );
    let module = blaze_starlark::eval::exec_module(
        compiled,
        &globals,
        &blaze_starlark::loader::LoadMap::new(),
        &ctx,
        &blaze_starlark::eval::EvalOptions::default(),
    )
    .unwrap();
    let dict = module.get("d").unwrap();
    let substitutions = blaze_actions::analysis::starlark::template_dict::get_all(&dict).unwrap();
    assert_eq!(substitutions.len(), 1);

    let recording = blaze_events::io::RecordingOutErr::new();
    let patcher = recording.out_err().get_system_patcher();
    patcher.start();
    let value = substitutions[0].get_value();
    patcher.close();

    assert_eq!(value.as_deref(), Ok("a,b"));
    // getCallerLocation is the location of the call in the caller's frame, which Java sets to
    // the call's left parenthesis (Eval.java:714 `call.getLparenLocation()`): column 10.
    assert_eq!(
        String::from_utf8(recording.get_error_stream().to_byte_array()).unwrap(),
        "/workspace/t.bzl:2:10: saw a\n/workspace/t.bzl:2:10: saw b\n"
    );
}
