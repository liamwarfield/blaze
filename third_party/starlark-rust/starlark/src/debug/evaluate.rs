/*
 * Copyright 2019 The Starlark in Rust Authors.
 * Copyright (c) Facebook, Inc. and its affiliates.
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     https://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

use dupe::Dupe; // BLAZE PATCH 0090

use crate::collections::Hashed; // BLAZE PATCH 0072
use crate::collections::SmallMap;
use crate::debug::inspect::to_scope_names_by_local_slot_id;
use crate::environment::slots::ModuleSlotId; // BLAZE PATCH 0072
use crate::eval::Evaluator;
use crate::eval::runtime::slots::LocalSlotIdCapturedOrNot;
use crate::syntax::AstModule;
use crate::values::FrozenStringValue;
use crate::values::Value;

impl<'v> Evaluator<'v, '_, '_> {
    /// BLAZE PATCH 0090: the heaps that own every frozen value a debugger statement evaluated
    /// by [`Evaluator::eval_statements_in_module_with_extra`] can reach besides those of the
    /// module it runs in: the heap of the predeclared names it is compiled against (the
    /// innermost Starlark frame's `Globals`) and every heap this evaluator's module and heap
    /// reference (a builtin hands out another heap's frozen value only by referencing that
    /// heap, `OwnedFrozenValue::owned_value` / `owned_frozen_value`). A value allocated on this
    /// module's own frozen heap is a constant of compiled code.
    pub fn debugger_statement_heaps(&self) -> crate::Result<Vec<crate::values::FrozenHeapRef>> { // BLAZE PATCH 0090
        let globals = self.top_frame_def_info_for_debugger()?.globals; // BLAZE PATCH 0090
        let mut heaps = vec![globals.heap().dupe()]; // BLAZE PATCH 0090
        heaps.extend(self.module().frozen_heap().referenced_heaps()); // BLAZE PATCH 0090
        heaps.extend(self.heap().referenced_heaps()); // BLAZE PATCH 0090
        Ok(heaps) // BLAZE PATCH 0090
    } // BLAZE PATCH 0090

    /// Evaluate statements in the existing context. This function is designed for debugging,
    /// not production use.
    ///
    /// There are lots of health warnings on this code. Might not work with frozen modules, unassigned variables,
    /// nested definitions etc. It would be a bad idea to rely on the results of continued execution
    /// after evaluating stuff randomly.
    pub fn eval_statements(&mut self, statements: AstModule) -> crate::Result<Value<'v>> {
        // We are doing a lot of funky stuff here. It's amazing anything works, so let's not push our luck with GC.
        self.disable_gc();

        // Everything must be evaluated with the current heap (or we'll lose memory), which means
        // the current module (eval.module_env).
        // We also want access to the module variables (fine), the locals (need to move them over),
        // and the frozen variables (move them over).
        // Afterwards, we want to put everything back - locals can move back to locals, modules
        // can stay where they are, but frozen values are discarded.

        // We want all the local variables to be available to the module, so we capture
        // everything before, shove the local variables into the module, and then revert after
        let original_module: SmallMap<FrozenStringValue, Option<Value<'v>>> = self
            .module_env
            .mutable_names()
            .all_names_and_slots()
            .into_iter()
            .map(|(name, slot)| (name, self.module_env.slots().get_slot(slot)))
            .collect();

        // Push all the frozen variables into the module
        if let Some(frozen) = self.top_frame_def_frozen_module(true)? {
            for (name, slot) in frozen.names.symbols() {
                if let Some(value) = frozen.get_slot(slot) {
                    self.module_env.set(&name, value.to_value())
                }
            }
        }

        // Push all local variables into the module
        let locals = self
            .call_stack
            .to_function_values()
            .into_iter()
            .rev()
            .find_map(to_scope_names_by_local_slot_id);
        if let Some(names) = &locals {
            for (slot, name) in names.iter().enumerate() {
                if let Some(value) = self
                    .current_frame
                    .get_slot_slow(LocalSlotIdCapturedOrNot(slot as u32))
                {
                    self.module_env.set(name, value)
                }
            }
        }

        let globals = self.top_frame_def_info_for_debugger()?.globals;
        let res = self.eval_module(statements, &globals);

        // Now put the Module back how it was before we started, as best we can
        // and move things into locals if that makes sense
        if let Some(names) = &locals {
            for (slot, name) in names.iter().enumerate() {
                if let Some(value) = self.module_env.get(name) {
                    self.current_frame
                        .set_slot_slow(LocalSlotIdCapturedOrNot(slot as u32), value)
                }
            }
            for (name, slot) in self.module_env.mutable_names().all_names_and_slots() {
                match original_module.get(&name) {
                    None => self.module_env.mutable_names().hide_name(&name),
                    Some(Some(value)) => self.module_env.slots().set_slot(slot, *value),
                    _ => {} // No way to unassign a previously assigned value yet
                }
            }
        }

        res
    }

    /// BLAZE PATCH 0072: Java's `Starlark.execFile` of a debugger statement in the module of the
    /// innermost Starlark function (net/starlark/java/eval/Module.java:121
    /// `Module.ofInnermostEnclosingStarlarkFunction`, used by Bazel's
    /// `ThreadHandler.doEvaluate`): the statements see that module's globals and its predeclared
    /// names (the innermost function's `Globals`), not the paused frame's locals, and what they
    /// assign is a global of that module.
    ///
    /// `module_globals` is `None` when that module is the one this evaluator executes: the
    /// statements run in it and their assignments stay. Otherwise it gives that module's
    /// globals (a frozen module's, as the caller keeps them): they are bound in this evaluator's
    /// module while the statements run, and the module is put back afterwards; the result's
    /// second part is then the given module's globals after the statements, in binding order
    /// (the given ones, then those the statements added).
    ///
    /// Garbage collection is off for the rest of this evaluation, as in `eval_statements`.
    pub fn eval_statements_in_module( // BLAZE PATCH 0072
        &mut self, // BLAZE PATCH 0072
        statements: AstModule, // BLAZE PATCH 0072
        module_globals: Option<&[(String, Value<'v>)]>, // BLAZE PATCH 0072
    ) -> crate::Result<(Value<'v>, Vec<(String, Value<'v>)>)> { // BLAZE PATCH 0072
        self.eval_statements_in_module_with_extra(statements, module_globals, None) // BLAZE PATCH 0072
    } // BLAZE PATCH 0072

    /// BLAZE PATCH 0072: [`Evaluator::eval_statements_in_module`] with another module's globals
    /// and its extra value (Java: its client data), which is the executing module's extra value
    /// while the statements run: a function they define belongs to that module (patch 0067,
    /// Java `StarlarkFunction.repr`, `<function f from CLIENT_DATA>`).
    pub fn eval_statements_in_module_with_extra( // BLAZE PATCH 0072
        &mut self, // BLAZE PATCH 0072
        statements: AstModule, // BLAZE PATCH 0072
        module_globals: Option<&[(String, Value<'v>)]>, // BLAZE PATCH 0072
        module_extra: Option<Value<'v>>, // BLAZE PATCH 0072
    ) -> crate::Result<(Value<'v>, Vec<(String, Value<'v>)>)> { // BLAZE PATCH 0072
        self.disable_gc(); // BLAZE PATCH 0072
        let globals = self.top_frame_def_info_for_debugger()?.globals; // BLAZE PATCH 0072
        let Some(module_globals) = module_globals else { // BLAZE PATCH 0072
            return Ok((self.eval_module(statements, &globals)?, Vec::new())); // BLAZE PATCH 0072
        }; // BLAZE PATCH 0072
        // The module as it was: its names in binding order, with their values.
        let original: Vec<(FrozenStringValue, ModuleSlotId, Option<Value<'v>>)> = self // BLAZE PATCH 0072
            .module_env // BLAZE PATCH 0072
            .mutable_names() // BLAZE PATCH 0072
            .all_names_and_slots() // BLAZE PATCH 0072
            .into_iter() // BLAZE PATCH 0072
            .map(|(name, slot)| (name, slot, self.module_env.slots().get_slot(slot))) // BLAZE PATCH 0072
            .collect(); // BLAZE PATCH 0072
        for (name, value) in module_globals { // BLAZE PATCH 0072
            self.module_env.set(name, *value); // BLAZE PATCH 0072
        } // BLAZE PATCH 0072
        let executing_extra = module_extra.map(|e| self.module_env.replace_extra_value(Some(e))); // BLAZE PATCH 0072
        let res = self.eval_module(statements, &globals); // BLAZE PATCH 0072
        if let Some(extra) = executing_extra { // BLAZE PATCH 0072
            self.module_env.replace_extra_value(extra); // BLAZE PATCH 0072
        } // BLAZE PATCH 0072
        // The given module's globals after the statements.
        let names = self.module_env.mutable_names().all_names_and_slots(); // BLAZE PATCH 0072
        let mut after: Vec<(String, Value<'v>)> = Vec::new(); // BLAZE PATCH 0072
        for (name, _) in module_globals { // BLAZE PATCH 0072
            if let Some(value) = self.module_env.get_any_visibility(Hashed::new(name)).map(|(v, _)| v) { // BLAZE PATCH 0072
                after.push((name.clone(), value)); // BLAZE PATCH 0072
            } // BLAZE PATCH 0072
        } // BLAZE PATCH 0072
        for (name, slot) in &names[original.len()..] { // BLAZE PATCH 0072
            if module_globals.iter().any(|(n, _)| n == name.as_str()) { // BLAZE PATCH 0072
                continue; // BLAZE PATCH 0072
            } // BLAZE PATCH 0072
            if let Some(value) = self.module_env.slots().get_slot(*slot) { // BLAZE PATCH 0072
                after.push((name.as_str().to_owned(), value)); // BLAZE PATCH 0072
            } // BLAZE PATCH 0072
        } // BLAZE PATCH 0072
        // Put the module back: the names added since are removed from the end (so that slot
        // numbers stay those of the names), and every slot gets its old value.
        for (name, slot) in names[original.len()..].iter().rev() { // BLAZE PATCH 0072
            self.module_env.mutable_names().hide_name(name.as_str()); // BLAZE PATCH 0072
            if let Some(v) = self.module_env.slots().get_slots_mut().get_mut(slot.0 as usize) { // BLAZE PATCH 0072
                *v = None; // BLAZE PATCH 0072
            } // BLAZE PATCH 0072
        } // BLAZE PATCH 0072
        for (_, slot, value) in &original { // BLAZE PATCH 0072
            if let Some(v) = self.module_env.slots().get_slots_mut().get_mut(slot.0 as usize) { // BLAZE PATCH 0072
                *v = *value; // BLAZE PATCH 0072
            } // BLAZE PATCH 0072
        } // BLAZE PATCH 0072
        Ok((res?, after)) // BLAZE PATCH 0072
    } // BLAZE PATCH 0072
}

#[cfg(test)]
mod tests {
    use itertools::Itertools;
    use starlark_derive::starlark_module;
    use starlark_syntax::error::StarlarkResultExt;

    use super::*;
    use crate as starlark;
    use crate::assert;
    use crate::environment::GlobalsBuilder;
    use crate::syntax::Dialect;
    use crate::wasm::is_wasm;

    #[starlark_module]
    fn debugger(builder: &mut GlobalsBuilder) {
        fn debug_evaluate<'v>(
            code: String,
            eval: &mut Evaluator<'v, '_, '_>,
        ) -> anyhow::Result<Value<'v>> {
            let ast = AstModule::parse("interactive", code, &Dialect::AllOptionsInternal)
                .into_anyhow_result()?;
            eval.eval_statements(ast).into_anyhow_result()
        }
    }

    #[test]
    fn test_debug_evaluate() {
        if is_wasm() {
            return;
        }

        let mut a = assert::Assert::new();
        a.disable_static_typechecking();
        a.globals_add(debugger);
        let check = r#"
assert_eq(debug_evaluate("1+2"), 3)
x = 10
assert_eq(debug_evaluate("x"), 10)
assert_eq(debug_evaluate("x = 5"), None)
assert_eq(x, 5)
y = [20]
debug_evaluate("y.append(30)")
assert_eq(y, [20, 30])
"#;
        // Check evaluation works at the root
        a.pass(check);
        // And inside functions
        a.pass(&format!(
            "def local():\n{}\nlocal()",
            check.lines().map(|x| format!("    {x}")).join("\n")
        ));

        // Check we get the right stack frames
        a.pass(
            r#"
def foo(x, y, z):
    return bar(y)
def bar(x):
    return debug_evaluate("x")
assert_eq(foo(1, 2, 3), 2)
"#,
        );

        // Check we can access module-level and globals
        a.pass(
            r#"
x = 7
def bar(y):
    return debug_evaluate("x + y")
assert_eq(bar(4), 4 + 7)
"#,
        );

        // Check module-level access works in imported modules
        a.module(
            "test",
            r#"
x = 7
z = 2
def bar(y):
    assert_eq(x, 7)
    debug_evaluate("x = 20")
    assert_eq(x, 7) # doesn't work for frozen variables
    return debug_evaluate("x + y + z")
"#,
        );
        a.pass("load('test', 'bar'); assert_eq(bar(4), 4 + 7 + 2)");
    }
}
