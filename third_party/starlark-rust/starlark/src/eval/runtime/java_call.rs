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
pub(crate) fn relocate(
    e: &mut crate::Error,
    span: &FrameSpan,
    caller_at: Option<FrameLocation>, // BLAZE PATCH 0083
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
                // BLAZE PATCH 0082: the frame stands where its location was last set: the `(`
                // of the last call that completed in the arguments bound so far.
                if let Some(call) = type_error_param(e).and_then(|p| last_call_up_to(span, &p)) { // BLAZE PATCH 0082
                    if let Some(last) = e.call_stack_mut().frames.last_mut() { // BLAZE PATCH 0082
                        last.location = Some(call); // BLAZE PATCH 0082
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

/// BLAZE PATCH 0082: the parameter of a builtin's argument type error, which Java raises while
/// it adds that argument (`ArgumentProcessor.addPositionalArg` / `addNamedArg`,
/// `BuiltinFunction.checkParamValue`: "in call to f(), parameter 'P' got value of type ..."),
/// before the location of the call is set again after the arguments (Eval.java:756).
fn type_error_param(e: &crate::Error) -> Option<String> { // BLAZE PATCH 0082
    let crate::ErrorKind::Value(a) = e.kind() else { // BLAZE PATCH 0082
        return None; // BLAZE PATCH 0082
    }; // BLAZE PATCH 0082
    if let Some(t) = a.downcast_ref::<BazelParamTypeError>() { // BLAZE PATCH 0082
        return Some(t.param.clone()); // BLAZE PATCH 0082
    } // BLAZE PATCH 0082
    let message = &a.downcast_ref::<JavaArgBinding>()?.0; // BLAZE PATCH 0082
    let rest = &message[message.find("parameter '")? + "parameter '".len()..]; // BLAZE PATCH 0082
    let (param, rest) = rest.split_once('\'')?; // BLAZE PATCH 0082
    rest.starts_with(" got value of type ").then(|| param.to_owned()) // BLAZE PATCH 0082
} // BLAZE PATCH 0082

/// BLAZE PATCH 0082: where Java's frame stands when the argument binding `param` fails in the call
/// at `call`: each call evaluated in an argument sets the frame's location to its `(` (Java
/// `evalCall`, `fr.setLocation`), the last one after its own arguments, so the frame is at the
/// last call that completed in the arguments added so far (the named argument `param`, else the
/// positional ones); `None` when there is none (the call's own `(` stays). The call's span as
/// the frame's location (its `(` is where Bazel prints it).
fn last_call_up_to(call: &FrameSpan, param: &str) -> Option<crate::codemap::FileSpan> { // BLAZE PATCH 0082
    use starlark_syntax::syntax::ast::ArgumentP; // BLAZE PATCH 0082
    use starlark_syntax::syntax::ast::AstExprP; // BLAZE PATCH 0082
    use starlark_syntax::syntax::ast::AstPayload; // BLAZE PATCH 0082
    use starlark_syntax::syntax::ast::ExprP; // BLAZE PATCH 0082
    use starlark_syntax::syntax::ast::StmtP; // BLAZE PATCH 0082
    // The call that completes last in `e` (calls complete after their parts).
    fn last_call<P: AstPayload>(e: &AstExprP<P>) -> Option<Span> { // BLAZE PATCH 0082
        match &e.node { // BLAZE PATCH 0082
            ExprP::Call(..) => return Some(e.span), // BLAZE PATCH 0082
            // A lambda's body runs when it is called, not here.
            ExprP::Lambda(..) => return None, // BLAZE PATCH 0082
            _ => {} // BLAZE PATCH 0082
        } // BLAZE PATCH 0082
        let mut last = None; // BLAZE PATCH 0082
        e.visit_expr(|c| { // BLAZE PATCH 0082
            if let Some(s) = last_call(c) { // BLAZE PATCH 0082
                last = Some(s); // BLAZE PATCH 0082
            } // BLAZE PATCH 0082
        }); // BLAZE PATCH 0082
        last // BLAZE PATCH 0082
    } // BLAZE PATCH 0082
    let file_span = call.span.to_file_span(); // BLAZE PATCH 0082
    // Parenthesized so that a call spanning lines parses; offsets shift by one.
    let src = format!("({}\n)", file_span.source_span()); // BLAZE PATCH 0082
    let ast = crate::syntax::AstModule::parse( // BLAZE PATCH 0082
        "call", // BLAZE PATCH 0082
        src, // BLAZE PATCH 0082
        &crate::syntax::Dialect::AllOptionsInternal, // BLAZE PATCH 0082
    ) // BLAZE PATCH 0082
    .ok()?; // BLAZE PATCH 0082
    let StmtP::Expression(e) = &ast.statement().node else { // BLAZE PATCH 0082
        return None; // BLAZE PATCH 0082
    }; // BLAZE PATCH 0082
    let ExprP::Call(_, args) = &e.node else { // BLAZE PATCH 0082
        return None; // BLAZE PATCH 0082
    }; // BLAZE PATCH 0082
    let args = &args.args; // BLAZE PATCH 0082
    let named = args // BLAZE PATCH 0082
        .iter() // BLAZE PATCH 0082
        .position(|a| matches!(&a.node, ArgumentP::Named(n, _) if n.node == param)); // BLAZE PATCH 0082
    let positional = args // BLAZE PATCH 0082
        .iter() // BLAZE PATCH 0082
        .take_while(|a| matches!(a.node, ArgumentP::Positional(_))) // BLAZE PATCH 0082
        .count(); // BLAZE PATCH 0082
    // PORT: a positional argument's type error is placed after the last positional argument
    // (the error names the parameter, not the argument's position).
    let upto = named.map_or(positional, |k| k + 1); // BLAZE PATCH 0082
    let last = args[..upto.min(args.len())] // BLAZE PATCH 0082
        .iter() // BLAZE PATCH 0082
        .filter_map(|a| match &a.node { // BLAZE PATCH 0082
            ArgumentP::Positional(x) // BLAZE PATCH 0082
            | ArgumentP::Named(_, x) // BLAZE PATCH 0082
            | ArgumentP::Args(x) // BLAZE PATCH 0082
            | ArgumentP::KwArgs(x) => last_call(x), // BLAZE PATCH 0082
        }) // BLAZE PATCH 0082
        .last()?; // BLAZE PATCH 0082
    let begin = file_span.span.begin().get() + last.begin().get() - 1; // BLAZE PATCH 0082
    let end = file_span.span.begin().get() + last.end().get() - 1; // BLAZE PATCH 0082
    Some(crate::codemap::FileSpan { // BLAZE PATCH 0082
        file: file_span.file.dupe(), // BLAZE PATCH 0082
        span: Span::new(crate::codemap::Pos::new(begin), crate::codemap::Pos::new(end)), // BLAZE PATCH 0082
    }) // BLAZE PATCH 0082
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
) -> Option<FrameLocation> { // BLAZE PATCH 0083
    if let Some(last) = last { // BLAZE PATCH 0083
        // From the call's `(` (where Bazel prints it) to its end: not a call expression of
        // its own, so that the error is not taken for the call's own.
        return Some(FrameLocation(from_lparen(last))); // BLAZE PATCH 0085
    } // BLAZE PATCH 0083
    // The caller is the entry below the callee just pushed.
    let (caller, _) = eval.call_stack.top_nth_frame_opt(1)?; // BLAZE PATCH 0083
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
