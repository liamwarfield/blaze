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

use crate::collections::SmallMap;
use crate::eval::Evaluator;
use crate::eval::compiler::def::Def;
use crate::eval::compiler::def::DefInfo; // BLAZE PATCH 0073
use crate::eval::compiler::def::FrozenDef;
use crate::eval::runtime::frame_span::FrameSpan; // BLAZE PATCH 0073
use crate::values::any::FrozenAnyValue; // BLAZE PATCH 0073
use crate::eval::runtime::slots::LocalSlotIdCapturedOrNot;
use crate::values::FrozenStringValue;
use crate::values::Value;
use crate::values::ValueLike;

pub(crate) fn to_scope_names_by_local_slot_id<'v>(x: Value<'v>) -> Option<&'v [FrozenStringValue]> {
    if x.unpack_frozen().is_some() {
        x.downcast_ref::<FrozenDef>()
            .map(|x| x.def_info.used.as_slice())
    } else {
        x.downcast_ref::<Def>().map(|x| x.def_info.used.as_slice())
    }
}

impl<'v> Evaluator<'v, '_, '_> {
    /// Obtain the local variables currently in scope. When at top-level these will be
    /// [`Module`](crate::environment::Module) variables, otherwise local definitions. The precise number of variables
    /// may change over time due to optimisation. The only legitimate use of this function is for debugging.
    pub fn local_variables(&self) -> SmallMap<String, Value<'v>> {
        inspect_local_variables(self).unwrap_or_else(|| inspect_module_variables(self))
    }

    /// Obtain variables for a specific stack frame.
    /// `frame_index` 0 = top frame, 1 = parent, etc.
    pub fn local_variables_at_frame(&self, frame_index: usize) -> SmallMap<String, Value<'v>> {
        if frame_index == 0 {
            return self.local_variables();
        }
        inspect_frame_variables(self, frame_index).unwrap_or_else(|| inspect_module_variables(self))
    }

    /// BLAZE PATCH 0071: the locals of every entry of the call stack, innermost first, as Java's
    /// `Debug.Frame.getLocals` (net/starlark/java/eval/StarlarkThread.java:203): `Some` (the
    /// assigned local slots by name) for a `def` or `lambda` frame, `None` for a native
    /// callable's frame, which has no locals. The bottom entry (the module's top level, or the
    /// call from Rust) is left out, as in [`Evaluator::call_stack`]. Only a `def` or `lambda`
    /// allocates a frame of slots, so native entries do not count when the frames are matched
    /// with the call stack (`local_variables_at_frame` counts them).
    ///
    /// BLAZE PATCH 0073: as Java's `getLocals`, a captured local is read through its cell; a free
    /// variable (a slot copied from the enclosing function) is no local; a comprehension variable
    /// is one only while the frame's position is in the comprehension's scope (Java
    /// `ComprehensionBinding.inScope`). A frame's position is where it called the next frame; the
    /// innermost frame stands at the start of a statement, never in a comprehension. Of two
    /// locals with one name the last that is shown keeps the first one's place (Java
    /// `ImmutableMap.Builder.buildKeepingLast`).
    pub fn locals_of_call_stack_frames(&self) -> Vec<Option<SmallMap<String, Value<'v>>>> { // BLAZE PATCH 0071
        self.debug_locals_walk().0 // BLAZE PATCH 0073
    } // BLAZE PATCH 0071

    /// BLAZE PATCH 0073: the locals of the module's top level while this evaluator executes a
    /// module (Java: the toplevel function's locals, its comprehension variables), as
    /// [`Evaluator::locals_of_call_stack_frames`]; `None` when it executes no module.
    pub fn locals_of_module_top_level(&self) -> Option<SmallMap<String, Value<'v>>> { // BLAZE PATCH 0073
        self.debug_locals_walk().1 // BLAZE PATCH 0073
    } // BLAZE PATCH 0073

    /// BLAZE PATCH 0071/0073: the walk of [`Evaluator::locals_of_call_stack_frames`].
    fn debug_locals_walk( // BLAZE PATCH 0073
        &self, // BLAZE PATCH 0073
    ) -> (Vec<Option<SmallMap<String, Value<'v>>>>, Option<SmallMap<String, Value<'v>>>) { // BLAZE PATCH 0073
        let count = self.call_stack.count(); // BLAZE PATCH 0071
        let mut frame = self.current_frame; // BLAZE PATCH 0071
        let mut callers = self.frame_stack.len(); // BLAZE PATCH 0071
        let mut res = Vec::with_capacity(count); // BLAZE PATCH 0071
        // The call the frame being looked at made (the next inner entry's call site).
        let mut position: Option<&FrameSpan> = None; // BLAZE PATCH 0073
        for n in 0..count.saturating_sub(1) { // BLAZE PATCH 0071
            let Some((function, call_site)) = self.call_stack.top_nth_frame_opt(n) else { // BLAZE PATCH 0073
                break; // BLAZE PATCH 0071
            }; // BLAZE PATCH 0071
            let Some(def_info) = def_info_of(function) else { // BLAZE PATCH 0073
                res.push(None); // BLAZE PATCH 0071
                position = call_site; // BLAZE PATCH 0073
                continue; // BLAZE PATCH 0071
            }; // BLAZE PATCH 0071
            res.push(Some(frame_locals(frame, &def_info, position))); // BLAZE PATCH 0073
            position = call_site; // BLAZE PATCH 0073
            // The caller's frame (`alloca_frame` pushed it when this function was entered).
            match callers.checked_sub(1) { // BLAZE PATCH 0071
                Some(c) => { // BLAZE PATCH 0071
                    callers = c; // BLAZE PATCH 0071
                    frame = self.frame_stack[c]; // BLAZE PATCH 0071
                } // BLAZE PATCH 0071
                None => frame = crate::eval::bc::frame::BcFramePtr::null(), // BLAZE PATCH 0071
            } // BLAZE PATCH 0071
        } // BLAZE PATCH 0071
        // The bottom entry is the module's top level while `eval_module` runs.
        let top_level = match (self.call_stack.top_nth_frame_opt(count.saturating_sub(1)), self.module_def_info) { // BLAZE PATCH 0073
            (Some((bottom, _)), Some(def_info)) if bottom.is_none() => { // BLAZE PATCH 0073
                Some(frame_locals(frame, &def_info, position)) // BLAZE PATCH 0073
            } // BLAZE PATCH 0073
            _ => None, // BLAZE PATCH 0073
        }; // BLAZE PATCH 0073
        (res, top_level) // BLAZE PATCH 0073
    } // BLAZE PATCH 0073
}

/// BLAZE PATCH 0073: the static info of a `def` or `lambda` value.
fn def_info_of(x: Value) -> Option<FrozenAnyValue<DefInfo>> { // BLAZE PATCH 0073
    if x.unpack_frozen().is_some() { // BLAZE PATCH 0073
        x.downcast_ref::<FrozenDef>().map(|x| x.def_info) // BLAZE PATCH 0073
    } else { // BLAZE PATCH 0073
        x.downcast_ref::<Def>().map(|x| x.def_info) // BLAZE PATCH 0073
    } // BLAZE PATCH 0073
} // BLAZE PATCH 0073

/// BLAZE PATCH 0073: the offset of the `(` of the call `span` covers (Java
/// `CallExpression.getLparenLocation`): the first `(` after the called expression, past
/// blanks, line continuations, comments and the `)` of a parenthesized callee; `None` when the
/// span is no call.
pub(crate) fn call_lparen(span: &crate::codemap::FileSpan) -> Option<u32> { // BLAZE PATCH 0073
    use starlark_syntax::syntax::ast::ExprP; // BLAZE PATCH 0073
    use starlark_syntax::syntax::ast::StmtP; // BLAZE PATCH 0073
    // Parenthesized so that a call spanning lines parses; offsets shift by one.
    let src = format!("({}\n)", span.source_span()); // BLAZE PATCH 0073
    let ast = crate::syntax::AstModule::parse( // BLAZE PATCH 0073
        "call", // BLAZE PATCH 0073
        src.clone(), // BLAZE PATCH 0073
        &crate::syntax::Dialect::AllOptionsInternal, // BLAZE PATCH 0073
    ) // BLAZE PATCH 0073
    .ok()?; // BLAZE PATCH 0073
    let StmtP::Expression(e) = &ast.statement().node else { // BLAZE PATCH 0073
        return None; // BLAZE PATCH 0073
    }; // BLAZE PATCH 0073
    let ExprP::Call(f, _) = &e.node else { // BLAZE PATCH 0073
        return None; // BLAZE PATCH 0073
    }; // BLAZE PATCH 0073
    let from = f.span.end().get() as usize; // BLAZE PATCH 0073
    let mut in_comment = false; // BLAZE PATCH 0073
    for (i, c) in src[from..].char_indices() { // BLAZE PATCH 0073
        if in_comment { // BLAZE PATCH 0073
            in_comment = c != '\n'; // BLAZE PATCH 0073
            continue; // BLAZE PATCH 0073
        } // BLAZE PATCH 0073
        match c { // BLAZE PATCH 0073
            '#' => in_comment = true, // BLAZE PATCH 0073
            '(' => return Some(span.span.begin().get() + (from + i - 1) as u32), // BLAZE PATCH 0073
            c if c.is_ascii_whitespace() || c == '\\' || c == ')' => {} // BLAZE PATCH 0073
            _ => return None, // BLAZE PATCH 0073
        } // BLAZE PATCH 0073
    } // BLAZE PATCH 0073
    None // BLAZE PATCH 0073
} // BLAZE PATCH 0073

/// BLAZE PATCH 0073: Java `StarlarkThread.Frame.getLocals` of the frame of slots `frame` of the
/// function `def_info`, standing at `position` (`None`: at a statement's start).
fn frame_locals<'v>( // BLAZE PATCH 0073
    frame: crate::eval::bc::frame::BcFramePtr<'v>, // BLAZE PATCH 0073
    def_info: &DefInfo, // BLAZE PATCH 0073
    position: Option<&FrameSpan>, // BLAZE PATCH 0073
) -> SmallMap<String, Value<'v>> { // BLAZE PATCH 0073
    let mut locals = SmallMap::new(); // BLAZE PATCH 0073
    if !frame.is_inititalized() { // BLAZE PATCH 0073
        return locals; // BLAZE PATCH 0073
    } // BLAZE PATCH 0073
    // The position as an offset in the function's file: a call's `(` (Java
    // `CallExpression.getLparenLocation`, the frame's location while the call runs; review
    // round 3 R3-1).
    let at = position // BLAZE PATCH 0073
        .map(|p| p.span.to_file_span()) // BLAZE PATCH 0073
        .filter(|p| p.file.filename() == def_info.codemap.filename()) // BLAZE PATCH 0073
        .map(|p| call_lparen(&p).unwrap_or(p.span.begin().get())); // BLAZE PATCH 0073
    for (slot, name) in def_info.used.as_slice().iter().enumerate() { // BLAZE PATCH 0073
        let slot = slot as u32; // BLAZE PATCH 0073
        // A free variable is a slot copied from the enclosing function.
        if def_info.parent.as_slice().iter().any(|c| c.child.0 == slot) { // BLAZE PATCH 0073
            continue; // BLAZE PATCH 0073
        } // BLAZE PATCH 0073
        if let Some(c) = def_info.comprehension_slots.as_slice().iter().find(|c| c.slot == slot) { // BLAZE PATCH 0073
            if !at.is_some_and(|at| c.in_scope(at)) { // BLAZE PATCH 0073
                continue; // BLAZE PATCH 0073
            } // BLAZE PATCH 0073
        } // BLAZE PATCH 0073
        let v = frame.get_slot_slow(LocalSlotIdCapturedOrNot(slot)); // BLAZE PATCH 0073
        // A local captured by a nested function holds a cell (Java: `Cell.x`).
        let v = match v { // BLAZE PATCH 0071
            Some(c) // BLAZE PATCH 0071
                if c.downcast_ref::<crate::values::layout::value_captured::ValueCaptured>().is_some() // BLAZE PATCH 0071
                    || c.downcast_ref::<crate::values::layout::value_captured::FrozenValueCaptured>().is_some() => // BLAZE PATCH 0071
            { // BLAZE PATCH 0071
                crate::values::layout::value_captured::value_captured_get(c) // BLAZE PATCH 0071
            } // BLAZE PATCH 0071
            v => v, // BLAZE PATCH 0071
        }; // BLAZE PATCH 0071
        if let Some(v) = v { // BLAZE PATCH 0071
            locals.insert(name.as_str().to_owned(), v); // BLAZE PATCH 0071
        } // BLAZE PATCH 0071
    } // BLAZE PATCH 0073
    locals // BLAZE PATCH 0073
} // BLAZE PATCH 0073

fn inspect_local_variables<'v>(
    eval: &Evaluator<'v, '_, '_>,
) -> Option<SmallMap<String, Value<'v>>> {
    // First we find the first entry on the call_stack which contains a Def (and thus has locals)
    let xs = eval.call_stack.to_function_values();
    let names = xs
        .into_iter()
        .rev()
        .find_map(to_scope_names_by_local_slot_id)?;
    let mut res = SmallMap::new();
    for (slot, name) in names.iter().enumerate() {
        // TODO(nga): correctly handle captured.
        if let Some(v) = eval
            .current_frame
            .get_slot_slow(LocalSlotIdCapturedOrNot(slot as u32))
        {
            res.insert(name.as_str().to_owned(), v);
        }
    }
    Some(res)
}

fn inspect_frame_variables<'v>(
    eval: &Evaluator<'v, '_, '_>,
    frame_index: usize,
) -> Option<SmallMap<String, Value<'v>>> {
    // frame_stack is pushed in alloca_frame: last element = most recent parent.
    // frame_index 1 = parent frame = frame_stack[len - 1], etc.
    let stack_idx = eval.frame_stack.len().checked_sub(frame_index)?;
    let frame_ptr = eval.frame_stack[stack_idx];
    if !frame_ptr.is_inititalized() {
        // Module-level frame (null ptr) — return module variables.
        return None;
    }

    // The call_stack has function values. The top of call_stack (count-1) is the
    // current function. For frame_index N, we want call_stack entry at count-1-N.
    // But call_stack entry 0 is typically the module, and entries 1..count are functions.
    // top_nth_function(0) = call_stack[count-1] = current function.
    // For frame_index N > 0, we want top_nth_function(N).
    let function = eval.call_stack.top_nth_function_opt(frame_index)?;
    let names = to_scope_names_by_local_slot_id(function)?;

    let mut res = SmallMap::with_capacity(names.len());
    for (slot, name) in names.iter().enumerate() {
        if let Some(v) = frame_ptr.get_slot_slow(LocalSlotIdCapturedOrNot(slot as u32)) {
            res.insert(name.as_str().to_owned(), v);
        }
    }
    Some(res)
}

fn inspect_module_variables<'v>(eval: &Evaluator<'v, '_, '_>) -> SmallMap<String, Value<'v>> {
    let mut res = SmallMap::new();
    for (name, slot) in eval.module_env.mutable_names().all_names_and_slots() {
        if let Some(v) = eval.module_env.slots().get_slot(slot) {
            res.insert(name.as_str().to_owned(), v);
        }
    }
    res
}

#[cfg(test)]
mod tests {
    use starlark_derive::starlark_module;
    use starlark_syntax::slice_vec_ext::SliceExt;

    use crate as starlark;
    use crate::assert;
    use crate::coerce::coerce;
    use crate::collections::SmallMap;
    use crate::environment::GlobalsBuilder;
    use crate::eval::Evaluator;
    use crate::values::dict::Dict;

    #[starlark_module]
    fn debugger(builder: &mut GlobalsBuilder) {
        fn debug_inspect_stack(eval: &mut Evaluator) -> anyhow::Result<Vec<String>> {
            Ok(eval.call_stack().into_frames().map(ToString::to_string))
        }

        fn debug_inspect_variables<'v>(
            eval: &mut Evaluator<'v, '_, '_>,
        ) -> anyhow::Result<Dict<'v>> {
            let mut sm = SmallMap::new();
            for (k, v) in eval.local_variables() {
                sm.insert_hashed(eval.heap().alloc_str(&k).get_hashed(), v);
            }
            Ok(Dict::new(coerce(sm)))
        }
    }

    #[test]
    fn test_debug_stack() {
        let mut a = assert::Assert::new();
        a.globals_add(debugger);
        a.pass(
            r#"
def assert_stack(want):
    stack = debug_inspect_stack()
    assert_eq([x.split(' ')[0] for x in stack[:-2]], want)

assert_stack([])

def f(): assert_stack(["g", "f"])
def g(): f()
g()
"#,
        );
    }

    #[test]
    fn test_debug_variables() {
        let mut a = assert::Assert::new();
        a.globals_add(debugger);
        a.pass(
            r#"
root = 12
_ignore = [x for x in [True]]
def f(x = 1, y = "test"):
    z = x + 5
    for _magic in [False, True]:
        continue
    assert_eq(debug_inspect_variables(), {"x": 1, "y": "hello", "z": 6, "_magic": True})
f(y = "hello")
assert_eq(debug_inspect_variables(), {"root": 12, "f": f, "_ignore": [True]})
"#,
        );
    }
}
