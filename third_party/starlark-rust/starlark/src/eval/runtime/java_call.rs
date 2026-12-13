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

//! BLAZE PATCH 0061: where Bazel locates an error raised while a call binds its arguments, and
//! errors Java raises in the caller before the callee is entered.
//!
//! Java: net/starlark/java/eval/Eval.java:672 Eval.evalCall. The callee is looked up
//! (`Starlark.getStarlarkCallable`: "'T' object is not callable") before any argument is
//! evaluated and before the call's location is set. A call with only positional arguments goes
//! through `evalPositionalOnlyCall`, whose `catch` sets the error location to the `(`. Any other
//! call sets the frame's location to the `(`, then binds each argument with
//! `ArgumentProcessor.addPositionalArg` / `addNamedArg`, whose errors (a parameter's type, an
//! unexpected or repeated keyword) leave `evalCall` without a location of their own: the
//! innermost enclosing node that catches and sets one gives it (`execAssignment`: the
//! assignment operator; `execFor`: the `for`; a comprehension's `for` clause: its `for`; a dict
//! comprehension's value: its `:`), else the frame keeps the `(`. `*x` that is not iterable and
//! `**x` that is not a dict fail in the caller at the `*` / `**`, without the callee's frame.

use std::fmt;

use dupe::Dupe;

use crate as starlark;
use crate::codemap::Span;
use crate::eval::runtime::arguments::FunctionError;
use crate::eval::runtime::frame_span::FrameSpan;
use crate::eval::runtime::frozen_file_span::FrozenFileSpan;
use crate::register_starlark_any;
use crate::values::any::FrozenAnyValue;
use crate::values::unpack::BazelParamTypeError;

/// The spans Java's `evalCall` uses for one call expression.
#[derive(Debug, PartialEq, Eq, Clone, Copy, Dupe, starlark_derive::StarlarkPagable)]
pub(crate) struct JavaCallSpans {
    /// The innermost enclosing node that sets the location of an error the call's argument
    /// binding raises; `None` when there is none (the `(` of the call stays).
    pub(crate) handler: Option<FrozenFileSpan>,
    /// The `*` of a `*args` argument.
    pub(crate) star: Option<FrozenFileSpan>,
    /// The `**` of a `**kwargs` argument.
    pub(crate) star_star: Option<FrozenFileSpan>,
    /// The call has positional arguments only (Java `evalPositionalOnlyCall`).
    pub(crate) positional_only: bool,
    /// BLAZE PATCH 0085: the call's `(` (Java `CallExpression.getLparenLocation`, the caller's
    /// location while the call runs).
    pub(crate) lparen: Option<FrozenFileSpan>, // BLAZE PATCH 0085
}

register_starlark_any!(JavaCallSpans);

/// [`JavaCallSpans`] of a call's [`FrameSpan`] (none for other spans).
#[derive(Copy, Clone, Dupe, Debug, Default, starlark_derive::StarlarkPagable)]
pub(crate) struct JavaCall(pub(crate) Option<FrozenAnyValue<JavaCallSpans>>);

impl PartialEq for JavaCall {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) => **a == **b,
            _ => false,
        }
    }
}

impl Eq for JavaCall {}

/// "'T' object is not callable" (Starlark.java:904 getStarlarkCallable), raised before the
/// callee is entered.
#[derive(Debug)]
pub(crate) struct JavaNotCallable(pub(crate) String);

impl fmt::Display for JavaNotCallable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for JavaNotCallable {}

/// An error of a builtin's argument binding raised by host code (Java
/// `BuiltinFunction.checkParamValue` and the other `addPositionalArg` / `addNamedArg` checks
/// that a host builtin performs itself). See [`crate::values::bazel_argument_binding_error`].
#[derive(Debug)]
pub(crate) struct JavaArgBinding(pub(crate) String);

impl fmt::Display for JavaArgBinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for JavaArgBinding {}

enum Kind {
    /// Raised while binding arguments (`addPositionalArg` / `addNamedArg`).
    Binding,
    /// `*x`: not iterable.
    Star,
    /// `**x`: not a dict, or a key that is not a string.
    StarStar,
    /// The callee is not callable.
    NotCallable,
}

fn kind(e: &crate::Error) -> Option<Kind> {
    match e.kind() {
        crate::ErrorKind::Function(a) => match a.downcast_ref::<FunctionError>()? {
            FunctionError::JavaBinding(_) | FunctionError::RepeatedKwarg { .. } => {
                Some(Kind::Binding)
            }
            FunctionError::JavaStar(_) => Some(Kind::Star),
            FunctionError::JavaStarStar(_) => Some(Kind::StarStar),
            _ => None,
        },
        crate::ErrorKind::Value(a) => {
            if a.downcast_ref::<BazelParamTypeError>().is_some()
                || a.downcast_ref::<JavaArgBinding>().is_some()
            {
                Some(Kind::Binding)
            } else if a.downcast_ref::<JavaNotCallable>().is_some() {
                Some(Kind::NotCallable)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Moves the error of a call at `span` to where Java reports it. Called once, when the call
/// stack is first captured, so the last frame is the callee of that call.
pub(crate) fn relocate<'v>(
    e: &mut crate::Error,
    span: &FrameSpan,
    caller_at: Option<FrameLocation>, // BLAZE PATCH 0083
    ran: JavaRan<'v, '_>, // BLAZE PATCH 0082
) {
    let Some(java) = span.java_call.0 else {
        return;
    };
    let Some(kind) = kind(e) else {
        return;
    };
    let at = |s: FrozenFileSpan| (s.span(), s.file());
    let target = match kind {
        Kind::Binding => {
            if java.positional_only {
                return;
            }
            let Some(h) = java.handler else {
                // BLAZE PATCH 0082: the frame stands where its location was last set when Java
                // added the failing argument: the `(` of the last call that ran in the
                // arguments added so far, else the call's own `(`.
                if let Some(call) = binding_frame_call(e, span, &ran) { // BLAZE PATCH 0082
                    let at = lparen_of(call); // BLAZE PATCH 0082
                    if let Some(last) = e.call_stack_mut().frames.last_mut() { // BLAZE PATCH 0082
                        last.location = Some(at.to_file_span()); // BLAZE PATCH 0082
                    } // BLAZE PATCH 0082
                    // A builtin's error stands where its frame does (`Error in NAME:`, no frame
                    // of its own); a `def`'s keeps its own span.
                    if e.span().is_none() { // BLAZE PATCH 0082
                        e.set_span(at.span(), &at.file()); // BLAZE PATCH 0082
                    } // BLAZE PATCH 0082
                } // BLAZE PATCH 0082
                return;
            };
            if let Some(last) = e.call_stack_mut().frames.last_mut() {
                last.location = Some(h.to_file_span());
            }
            // A builtin's error has no span yet: give it the call site's, so that it stays a
            // builtin's error (`Error in NAME:`). A `def`'s keeps its own (Java shows the `def`).
            if e.span().is_none() {
                let (s, file) = at(h);
                e.set_span(s, &file);
            }
            return;
        }
        Kind::Star => java.star,
        Kind::StarStar => java.star_star,
        // BLAZE PATCH 0083: raised before the call sets the frame's location: the frame stands
        // where it was (its last call, or its function's own location).
        Kind::NotCallable => java.handler.or(caller_at.map(|c| c.0)).or(Some(span.span)), // BLAZE PATCH 0083
    };
    let Some(target) = target else {
        return;
    };
    e.call_stack_mut().frames.pop();
    let (s, file) = at(target);
    e.replace_span(s, &file);
}

/// BLAZE PATCH 0082: an entry of `Evaluator::java_arg_marks`.
#[derive(Clone, Copy)] // BLAZE PATCH 0082
pub(crate) enum JavaArgMark { // BLAZE PATCH 0082
    /// The arguments of a call start.
    Begin, // BLAZE PATCH 0082
    /// The frame's location after an argument was evaluated.
    After(Option<&'static FrameSpan>), // BLAZE PATCH 0082
} // BLAZE PATCH 0082

/// BLAZE PATCH 0082: the marks after the `Begin` at `begin`, one per argument.
pub(crate) fn marks_after( // BLAZE PATCH 0082
    marks: &[JavaArgMark], // BLAZE PATCH 0082
    begin: usize, // BLAZE PATCH 0082
) -> Vec<Option<&'static FrameSpan>> { // BLAZE PATCH 0082
    marks[begin + 1..] // BLAZE PATCH 0082
        .iter() // BLAZE PATCH 0082
        .map(|m| match m { // BLAZE PATCH 0082
            JavaArgMark::After(c) => *c, // BLAZE PATCH 0082
            JavaArgMark::Begin => None, // BLAZE PATCH 0082
        }) // BLAZE PATCH 0082
        .collect() // BLAZE PATCH 0082
} // BLAZE PATCH 0082

/// BLAZE PATCH 0082: what ran before a call failed, for where Java's frame stood: the caller's
/// last call when the callee failed (Java `fr.loc`), the callee, and the frame's location after
/// each argument of the call (`None`: not recorded; then no call ran after the first argument).
pub(crate) struct JavaRan<'v, 'm> { // BLAZE PATCH 0082
    pub(crate) caller_call: Option<&'static FrameSpan>, // BLAZE PATCH 0082
    pub(crate) function: crate::values::Value<'v>, // BLAZE PATCH 0082
    pub(crate) marks: Option<&'m [Option<&'static FrameSpan>]>, // BLAZE PATCH 0082
} // BLAZE PATCH 0082

/// BLAZE PATCH 0082: the call that set the frame's location last before Java raised the binding
/// error `e` of the call at `span` (Java `fr.setLocation` in each `evalCall`, Eval.java:715,
/// :762, :788): with recorded marks, the last call after the failing argument was added;
/// otherwise the caller's last call. `None` when no call ran in the arguments up to there (the
/// frame stands at the call's own `(`).
fn binding_frame_call( // BLAZE PATCH 0082
    e: &crate::Error, // BLAZE PATCH 0082
    span: &FrameSpan, // BLAZE PATCH 0082
    ran: &JavaRan, // BLAZE PATCH 0082
) -> Option<&'static FrameSpan> { // BLAZE PATCH 0082
    let at = match ran.marks { // BLAZE PATCH 0082
        Some(marks) => match binding_argument(e, span, ran.function) { // BLAZE PATCH 0082
            Some(k) => *marks.get(k)?, // BLAZE PATCH 0082
            None => ran.caller_call, // BLAZE PATCH 0082
        }, // BLAZE PATCH 0082
        None => ran.caller_call, // BLAZE PATCH 0082
    }?; // BLAZE PATCH 0082
    // A call that ran in the arguments lies between the `(` and the end of the call; any other
    // is the frame's location before the call set it to its `(`.
    let lparen = span.java_call.0?.lparen?; // BLAZE PATCH 0082
    let inside = at.span.file() == span.span.file() // BLAZE PATCH 0082
        && at.span.span().begin() > lparen.span().begin() // BLAZE PATCH 0082
        && at.span.span().end() <= span.span.span().end(); // BLAZE PATCH 0082
    inside.then_some(at) // BLAZE PATCH 0082
} // BLAZE PATCH 0082

/// BLAZE PATCH 0082: the name a binding error is about: the parameter of a type error ("in call
/// to f(), parameter 'P' got value of type ..."), else the keyword of "unexpected keyword
/// argument 'K'", "named argument for positional-only parameter 'K'", "multiple values for
/// (keyword) argument 'K'" / "parameter 'K'". Whether it is a type error.
fn binding_name(e: &crate::Error) -> Option<(String, bool)> { // BLAZE PATCH 0082
    let text = match e.kind() { // BLAZE PATCH 0082
        crate::ErrorKind::Value(a) => { // BLAZE PATCH 0082
            if let Some(t) = a.downcast_ref::<BazelParamTypeError>() { // BLAZE PATCH 0082
                return Some((t.param.clone(), true)); // BLAZE PATCH 0082
            } // BLAZE PATCH 0082
            a.downcast_ref::<JavaArgBinding>()?.0.clone() // BLAZE PATCH 0082
        } // BLAZE PATCH 0082
        crate::ErrorKind::Function(a) => match a.downcast_ref::<FunctionError>()? { // BLAZE PATCH 0082
            FunctionError::JavaBinding(t) => t.clone(), // BLAZE PATCH 0082
            FunctionError::RepeatedKwarg { name, .. } => return Some((name.clone(), false)), // BLAZE PATCH 0082
            _ => return None, // BLAZE PATCH 0082
        }, // BLAZE PATCH 0082
        _ => return None, // BLAZE PATCH 0082
    }; // BLAZE PATCH 0082
    if let Some(i) = text.find(", parameter '") { // BLAZE PATCH 0082
        let rest = &text[i + ", parameter '".len()..]; // BLAZE PATCH 0082
        let (param, rest) = rest.split_once('\'')?; // BLAZE PATCH 0082
        if rest.starts_with(" got value of type ") { // BLAZE PATCH 0082
            return Some((param.to_owned(), true)); // BLAZE PATCH 0082
        } // BLAZE PATCH 0082
        // A parameter disabled by a flag, given by name (patch 0094).
        if rest.starts_with(" is ") { // BLAZE PATCH 0094
            return Some((param.to_owned(), false)); // BLAZE PATCH 0094
        } // BLAZE PATCH 0094
    } // BLAZE PATCH 0082
    let rest = text.strip_suffix('\'').unwrap_or(&text); // BLAZE PATCH 0082
    let rest = match rest.find(" got ") { // BLAZE PATCH 0082
        Some(i) => &rest[i..], // BLAZE PATCH 0082
        None => return None, // BLAZE PATCH 0082
    }; // BLAZE PATCH 0082
    // The keyword is quoted last; a spelling hint ("(did you mean 'x'?)") follows the quote.
    let rest = rest.split(" (did you mean").next()?; // BLAZE PATCH 0082
    let rest = rest.strip_suffix('\'').unwrap_or(rest); // BLAZE PATCH 0082
    let q = rest.rfind('\'')?; // BLAZE PATCH 0082
    Some((rest[q + 1..].to_owned(), false)) // BLAZE PATCH 0082
} // BLAZE PATCH 0082

/// BLAZE PATCH 0082: the index, in the call's source order (positional, named, `*args`,
/// `**kwargs`), of the argument whose addition raised the binding error `e` (Java
/// `addPositionalArg` / `addNamedArg`): the named argument it names; for a positional
/// parameter's type error the positional argument bound to it (or the `*args` that supplied
/// it); else the `**kwargs`.
fn binding_argument( // BLAZE PATCH 0082
    e: &crate::Error, // BLAZE PATCH 0082
    span: &FrameSpan, // BLAZE PATCH 0082
    function: crate::values::Value, // BLAZE PATCH 0082
) -> Option<usize> { // BLAZE PATCH 0082
    use starlark_syntax::syntax::ast::ArgumentP; // BLAZE PATCH 0082
    use starlark_syntax::syntax::ast::ExprP; // BLAZE PATCH 0082
    use starlark_syntax::syntax::ast::StmtP; // BLAZE PATCH 0082
    let (name, type_error) = binding_name(e)?; // BLAZE PATCH 0082
    // The call's arguments (their kinds and names), parsed from its text; parenthesized so that
    // a call spanning lines parses.
    let src = format!("({}\n)", span.span.to_file_span().source_span()); // BLAZE PATCH 0082
    let ast = crate::syntax::AstModule::parse( // BLAZE PATCH 0082
        "call", // BLAZE PATCH 0082
        src, // BLAZE PATCH 0082
        &crate::syntax::Dialect::AllOptionsInternal, // BLAZE PATCH 0082
    ) // BLAZE PATCH 0082
    .ok()?; // BLAZE PATCH 0082
    let StmtP::Expression(x) = &ast.statement().node else { // BLAZE PATCH 0082
        return None; // BLAZE PATCH 0082
    }; // BLAZE PATCH 0082
    let ExprP::Call(_, args) = &x.node else { // BLAZE PATCH 0082
        return None; // BLAZE PATCH 0082
    }; // BLAZE PATCH 0082
    let args = &args.args; // BLAZE PATCH 0082
    if let Some(k) = args // BLAZE PATCH 0082
        .iter() // BLAZE PATCH 0082
        .position(|a| matches!(&a.node, ArgumentP::Named(n, _) if n.node == name)) // BLAZE PATCH 0082
    { // BLAZE PATCH 0082
        return Some(k); // BLAZE PATCH 0082
    } // BLAZE PATCH 0082
    let star = args.iter().position(|a| matches!(a.node, ArgumentP::Args(_))); // BLAZE PATCH 0082
    let star_star = args.iter().position(|a| matches!(a.node, ArgumentP::KwArgs(_))); // BLAZE PATCH 0082
    if !type_error { // BLAZE PATCH 0082
        return star_star; // BLAZE PATCH 0082
    } // BLAZE PATCH 0082
    let positional = args // BLAZE PATCH 0082
        .iter() // BLAZE PATCH 0082
        .take_while(|a| matches!(a.node, ArgumentP::Positional(_))) // BLAZE PATCH 0082
        .count(); // BLAZE PATCH 0082
    match crate::values::function::java_positional_index(function, &name) { // BLAZE PATCH 0082
        Some(i) if i < positional => Some(i), // BLAZE PATCH 0082
        Some(_) => star, // BLAZE PATCH 0082
        // A named-only parameter supplied by `**kwargs`.
        None => star_star, // BLAZE PATCH 0082
    } // BLAZE PATCH 0082
} // BLAZE PATCH 0082

/// BLAZE PATCH 0085: the span from a call's `(` to its end (Bazel prints the `(`; the span is no
/// call expression of its own), or the call's span when its `(` is not recorded.
pub(crate) fn from_lparen(call: &FrameSpan) -> FrozenFileSpan { // BLAZE PATCH 0085
    match call.java_call.0.and_then(|j| j.lparen) { // BLAZE PATCH 0085
        Some(l) => FrozenFileSpan::new( // BLAZE PATCH 0085
            call.span.file(), // BLAZE PATCH 0085
            Span::new(l.span().begin(), call.span.span().end()), // BLAZE PATCH 0085
        ), // BLAZE PATCH 0085
        None => call.span, // BLAZE PATCH 0085
    } // BLAZE PATCH 0085
} // BLAZE PATCH 0085

/// BLAZE PATCH 0082: a call's `(` (Java `CallExpression.getLparenLocation`), or the call's span
/// when its `(` is not recorded.
pub(crate) fn lparen_of(call: &FrameSpan) -> FrozenFileSpan { // BLAZE PATCH 0082
    call.java_call.0.and_then(|j| j.lparen).unwrap_or(call.span) // BLAZE PATCH 0082
} // BLAZE PATCH 0082

/// BLAZE PATCH 0083: where a frame stands (Java `StarlarkThread.Frame.loc` between calls).
#[derive(Clone, Copy)]
pub(crate) struct FrameLocation(pub(crate) FrozenFileSpan); // BLAZE PATCH 0083

/// BLAZE PATCH 0083: the location of the frame that runs the call on top of `eval`'s call
/// stack's caller (the entry below the one just pushed): its last call `last`, else its
/// function's own location (`StarlarkThread.push`: `fn.getLocation()`; a `def`'s name, a
/// `lambda`, the start of the file for the top level).
pub(crate) fn frame_location( // BLAZE PATCH 0083
    eval: &crate::eval::Evaluator, // BLAZE PATCH 0083
    last: Option<&'static FrameSpan>, // BLAZE PATCH 0083
    statement: Option<FrozenFileSpan>, // BLAZE PATCH 0091
) -> Option<FrameLocation> { // BLAZE PATCH 0083
    frame_location_nth(eval, last, statement, 1) // BLAZE PATCH 0074
} // BLAZE PATCH 0074

/// BLAZE PATCH 0074: where the running frame stands (Java `fr.loc`; the top entry of `eval`'s
/// call stack), for an error no handler locates ("too many steps", Eval.java:295, :547).
pub(crate) fn running_frame_location(eval: &crate::eval::Evaluator) -> Option<FrameLocation> { // BLAZE PATCH 0074
    frame_location_nth(eval, eval.java_frame_call, eval.java_statement_loc, 0) // BLAZE PATCH 0074
} // BLAZE PATCH 0074

/// BLAZE PATCH 0074: [`frame_location`] of the frame of the `nth` entry from the top of the call
/// stack.
fn frame_location_nth( // BLAZE PATCH 0074
    eval: &crate::eval::Evaluator, // BLAZE PATCH 0074
    last: Option<&'static FrameSpan>, // BLAZE PATCH 0074
    statement: Option<FrozenFileSpan>, // BLAZE PATCH 0074
    nth: usize, // BLAZE PATCH 0074
) -> Option<FrameLocation> { // BLAZE PATCH 0074
    if let Some(last) = last { // BLAZE PATCH 0083
        // The call's `(` (where Bazel prints it): not a call expression of its own, so that the
        // error is not taken for that call's own.
        return Some(FrameLocation(lparen_of(last))); // BLAZE PATCH 0082
    } // BLAZE PATCH 0083
    // BLAZE PATCH 0091: with a debugger, the start of the frame's last statement.
    if let Some(statement) = statement { // BLAZE PATCH 0091
        return Some(FrameLocation(statement)); // BLAZE PATCH 0091
    } // BLAZE PATCH 0091
    // The caller is the entry below the callee just pushed (`nth` 1), or the running frame (0).
    let (caller, _) = eval.call_stack.top_nth_frame_opt(nth)?; // BLAZE PATCH 0074
    if let Some(info) = crate::eval::compiler::def::DefModule::def_info_of_function(caller) { // BLAZE PATCH 0083
        return Some(FrameLocation(info.declaration_span)); // BLAZE PATCH 0083
    } // BLAZE PATCH 0083
    // The top level of the module: the start of its file.
    if caller.is_none() { // BLAZE PATCH 0083
        let info = eval.module_def_info?; // BLAZE PATCH 0083
        return Some(FrameLocation(FrozenFileSpan::new(info.codemap, Span::default()))); // BLAZE PATCH 0083
    } // BLAZE PATCH 0083
    None // BLAZE PATCH 0083
} // BLAZE PATCH 0083

/// The span of the first `needle` in the source between `from` and `to` (comments skipped).
pub(crate) fn find_token(
    codemap: &crate::codemap::CodeMap,
    from: crate::codemap::Pos,
    to: crate::codemap::Pos,
    needle: &str,
) -> Option<Span> {
    if to < from {
        return None;
    }
    let text = codemap.source_span(Span::new(from, to));
    let mut in_comment = false;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'\n' {
            in_comment = false;
        } else if !in_comment {
            if c == b'#' {
                in_comment = true;
            } else if text[i..].starts_with(needle) {
                let at = from + i as u32;
                return Some(Span::new(at, at + needle.len() as u32));
            }
        }
        i += 1;
    }
    None
}

/// The span of the last `needle` before `to`, searching back from `to` to `from`.
pub(crate) fn find_token_back(
    codemap: &crate::codemap::CodeMap,
    from: crate::codemap::Pos,
    to: crate::codemap::Pos,
    needle: &str,
) -> Option<Span> {
    if to < from {
        return None;
    }
    let text = codemap.source_span(Span::new(from, to));
    let i = text.rfind(needle)?;
    let at = from + i as u32;
    Some(Span::new(at, at + needle.len() as u32))
}
