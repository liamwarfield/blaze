//! Test support: Java's `StarlarkRuleContextTest` harness, `new StarlarkRuleContext(
//! getRuleContextForStarlark(target), null)` evaluated through `BazelEvaluationTestCase`
//! (`ev.update("ruleContext", ctx)`, `ev.exec(...)`, `ev.eval(...)`).
//!
//! The evaluation runs as a rule implementation does ([`build_rule`]): an analysis thread with
//! the rule context's payload, a fresh module whose frozen heap references the package's .bzl
//! heaps, and the `ctx` value of the rule context bound as `ruleContext`. The caller passes the
//! predeclared bindings of the .bzl environment (Java's `BazelEvaluationTestCase` thread has the
//! build API symbols), which this crate cannot build.
//!
//! [`build_rule`]: super::starlark_rule_configured_target_util::build_rule

use std::cell::RefCell;

use blaze_starlark::{EvalError, FileKind};
use starlark::environment::{FrozenModule, Globals, Module};
use starlark::eval::Evaluator;
use starlark::values::{OwnedFrozenValue, Value, ValueLike};

use super::starlark_action_factory::finish_pending_actions;
use super::starlark_rule_configured_target_util::analysis_thread_context;
use super::starlark_rule_context::StarlarkRuleContext;
use super::thread_payload::{AnalysisKeepAlive, AnalysisThreadPayload, RuleContextHandle};
use crate::rule::rule_context::RuleContext;

/// `BazelEvaluationTestCase.DEFAULT_LABEL`, the label of the test's module.
// Java: src/test/java/com/google/devtools/build/lib/starlark/util/BazelEvaluationTestCase.java:73 BazelEvaluationTestCase.DEFAULT_LABEL
const TEST_MODULE_LABEL: &str = "//test:label";

/// The evaluation helper of a test (Java `BazelEvaluationTestCase` with `ruleContext` set).
pub struct RuleContextEval<'v, 'a> {
    module: &'a Module<'v>,
    eval: Evaluator<'v, 'a, 'a>,
    globals: Globals,
    counter: usize,
    handle: RuleContextHandle,
}

impl<'v, 'a> RuleContextEval<'v, 'a> {
    /// `ev.exec(lines...)`: executes the statements in the test's module.
    pub fn exec(&mut self, lines: &[&str]) -> Result<(), EvalError> {
        self.run(lines).map(|_| ())
    }

    /// `ev.eval(lines...)`: executes the lines and returns the value of the last expression
    /// statement (`None` if the last statement is not an expression).
    pub fn eval(&mut self, lines: &[&str]) -> Result<Value<'v>, EvalError> {
        self.run(lines)
    }

    /// `ev.checkEvalErrorContains(msg, lines...)`: executing the lines fails with an error whose
    /// message (without the call stack) contains `msg`.
    pub fn check_eval_error_contains(&mut self, msg: &str, lines: &[&str]) {
        match self.run(lines) {
            Ok(v) => panic!("expected an error containing {msg:?}, got {}", v.to_repr()),
            Err(e) => assert!(
                e.message.contains(msg),
                "error {:?} does not contain {msg:?}",
                e.message
            ),
        }
    }

    /// `ev.update(name, value)`.
    pub fn update(&mut self, name: &str, value: Value<'v>) {
        self.module.set(name, value);
    }

    /// The heap of the test's module.
    pub fn heap(&self) -> starlark::values::Heap<'v> {
        self.module.heap()
    }

    /// `assertThat(ruleContext.getRuleContext().getConfiguration()).isSameInstanceAs(v)`: `v` is
    /// a configuration value (`ctx.configuration`) wrapping the rule context's configuration.
    pub fn is_rule_context_configuration(&self, v: Value<'v>) -> bool {
        v.downcast_ref::<super::starlark_configuration::StarlarkConfiguration>()
            .is_some_and(|c| std::sync::Arc::ptr_eq(&c.0, self.handle.borrow().get_configuration()))
    }

    /// The evaluator (for calling functions, e.g. `eval_function`).
    pub fn evaluator(&mut self) -> &mut Evaluator<'v, 'a, 'a> {
        &mut self.eval
    }

    fn run(&mut self, lines: &[&str]) -> Result<Value<'v>, EvalError> {
        self.counter += 1;
        let source = lines.join("\n");
        let compiled =
            blaze_starlark::eval::compile(FileKind::Bzl, &format!("eval{}", self.counter), source)?;
        self.eval
            .eval_module(compiled.ast, &self.globals)
            .map_err(|e| EvalError::from_starlark(&e))
    }
}

/// Runs `f` with a [`RuleContextEval`] over `rule_context` (see the module comment).
/// `predeclared` are the bindings of the .bzl environment (name, value).
pub fn with_rule_context_evaluator<R>(
    rule_context: &mut RuleContext,
    predeclared: &[(String, OwnedFrozenValue)],
    f: impl for<'v, 'a> FnOnce(&mut RuleContextEval<'v, 'a>) -> R,
) -> R {
    run(rule_context, predeclared, false, f).0
}

/// [`with_rule_context_evaluator`], then registers the actions the evaluation created with the
/// rule context, so that `getAnalysisEnvironment().getRegisteredActions()` lists them as Java's
/// does after `ev.exec`.
///
/// Java registers each action when it is created; Blaze builds an action holding Starlark values
/// once the module is frozen (`finish_pending_actions`, as a rule implementation does). So the
/// test module is frozen after `f` returns and the actions are built then, in creation order.
/// The frozen module is returned: a value the test bound with [`RuleContextEval::update`] can be
/// read from it as a frozen value.
pub fn with_rule_context_evaluator_registering_actions<R>(
    rule_context: &mut RuleContext,
    predeclared: &[(String, OwnedFrozenValue)],
    f: impl for<'v, 'a> FnOnce(&mut RuleContextEval<'v, 'a>) -> R,
) -> (R, FrozenModule) {
    let (result, frozen) = run(rule_context, predeclared, true, f);
    (result, frozen.expect("the module is frozen"))
}

fn run<R>(
    rule_context: &mut RuleContext,
    predeclared: &[(String, OwnedFrozenValue)],
    register_actions: bool,
    f: impl for<'v, 'a> FnOnce(&mut RuleContextEval<'v, 'a>) -> R,
) -> (R, Option<FrozenModule>) {
    let thread = analysis_thread_context(rule_context);
    let semantics = thread.semantics.clone();
    let cell: RefCell<&mut RuleContext> = RefCell::new(rule_context);
    // SAFETY: `cell` outlives the evaluation below, the only user of the handle; the payload is
    // taken back before `cell` is dropped (as in `build_rule`).
    let handle = unsafe { RuleContextHandle::new(&cell) };
    let thread = thread.with_payload(AnalysisThreadPayload::new(handle));
    let (result, frozen) = Module::with_temp_heap(|module| {
        let module_heaps = handle
            .borrow()
            .get_rule()
            .get_package_declarations()
            .get_module_heaps();
        for heap in &module_heaps {
            module.frozen_heap().add_reference(heap);
        }
        // Java's BazelEvaluationTestCase module has a BazelModuleContext for its label
        // (`//test:label`) with an empty repository mapping: `Label()` at its top level resolves
        // against that package.
        // Java: src/test/java/com/google/devtools/build/lib/starlark/util/BazelEvaluationTestCase.java:198 BazelEvaluationTestCase.newModule
        // BazelModuleContext.create(createFakeModuleKeyForTesting(label), RepositoryMapping.EMPTY,
        // label.toString(), loads = [], bzlTransitiveDigest = new byte[0], ...)
        let module_context = std::sync::Arc::new(blaze_packages::bzl_context::BazelModuleContext {
            label: blaze_cmdline::Label::parse_canonical(TEST_MODULE_LABEL)
                .expect("a canonical label"),
            is_builtins: false,
            repo_mapping: blaze_cmdline::repository_mapping::EMPTY.clone(),
            filename: TEST_MODULE_LABEL.to_owned(),
            loads: Vec::new(),
            bzl_transitive_digest: Vec::new(),
        });
        let keep_alive = module
            .heap()
            .alloc(AnalysisKeepAlive::with_module_context(module_context));
        module.set_extra_value(keep_alive);
        for (name, value) in predeclared {
            module.set(name, blaze_starlark::eval::frozen_into(&module, value));
        }
        let result = {
            let eval = blaze_starlark::eval::new_evaluator(
                &module,
                &thread,
                blaze_starlark::eval::EvaluationKind::File,
                None,
            );
            // new StarlarkRuleContext(ruleContext, null): the rule context's `ctx`.
            let ctx = StarlarkRuleContext::create(handle, None, module.heap())
                .unwrap_or_else(|e| panic!("StarlarkRuleContext: {e:?}"));
            let ctx_value = module.heap().alloc(ctx);
            let ctx_index = keep_alive
                .downcast_ref::<AnalysisKeepAlive>()
                .expect("keep-alive list")
                .push(ctx_value);
            AnalysisThreadPayload::from_or_fail(&eval, "createRuleContext")
                .expect("analysis payload")
                .starlark_rule_context = Some(ctx_index);
            // ev.update("ruleContext", ctx)
            module.set("ruleContext", ctx_value);
            let mut ev = RuleContextEval {
                module: &module,
                eval,
                globals: blaze_starlark::env::universe_builder(&semantics).build(),
                counter: 0,
                handle,
            };
            f(&mut ev)
        };
        let frozen = register_actions.then(|| {
            module
                .freeze()
                .unwrap_or_else(|e| panic!("freezing the test module: {e:?}"))
        });
        (result, frozen)
    });
    let payload = thread
        .take_payload::<AnalysisThreadPayload>()
        .expect("the analysis payload is only taken here");
    let rule_context: &mut RuleContext = cell.into_inner();
    if let Some(frozen) = &frozen {
        let keep_alive = frozen
            .owned_extra_value()
            .expect("the keep-alive list is the module's extra value");
        finish_pending_actions(payload.pending_actions, &keep_alive, rule_context);
    }
    (result, frozen)
}
