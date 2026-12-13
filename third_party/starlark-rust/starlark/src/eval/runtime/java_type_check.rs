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

//! BLAZE PATCH 0098: Java's dynamic type checks of a `def` with a static type, under
//! `--experimental_starlark_type_checking`: each default value when the `def` runs
//! (net/starlark/java/eval/Eval.java:186-197 `Eval.newFunction`), each argument bound by the call
//! and the return value (net/starlark/java/eval/StarlarkFunction.java:540-586
//! `ArgumentProcessor.call`).
//!
//! The types and the subtype relation are the embedder's (Java's `StarlarkType`,
//! `TypeChecker.isValueSubtypeOf`, `TypeChecker.type`): the embedder gives the evaluator a
//! [`JavaFunctionTypes`] before it compiles a file
//! ([`Evaluator::set_java_function_types`](crate::eval::Evaluator::set_java_function_types)), and
//! each `def` or `lambda` compiled then keeps the [`JavaFunctionType`] it names (Java
//! `Resolver.Function.getFunctionType`, `StarlarkFunction.getStarlarkType`). The flag is read
//! through the embedder's `register_java_semantics_flag` (patch 0094) each time, as Java reads the
//! thread's semantics.

use std::sync::Arc;

use crate::values::Value;

/// Java `StarlarkSemantics.EXPERIMENTAL_STARLARK_TYPE_CHECKING`'s key
/// (net/starlark/java/eval/StarlarkSemantics.java:272; a boolean key, default false, its leading
/// `-`).
pub(crate) const EXPERIMENTAL_STARLARK_TYPE_CHECKING: &str =
    "-experimental_starlark_type_checking";

/// The static type of one `def` or `lambda` (Java `Types.CallableType`), as the dynamic checks
/// use it. `Any` is a supertrait so that the embedder can downcast a type it gave back to its
/// own type (`&*t as &dyn Any`), as Java's `TypeChecker.type` returns the `CallableType` itself.
pub trait JavaFunctionType: std::any::Any + Send + Sync + 'static {
    /// Java `getParameterTypes().size()`: the parameters that are not `*args`/`**kwargs`, in
    /// Java's order (ordinary, then keyword-only).
    fn parameter_count(&self) -> usize;

    /// `None` when `value` is a subtype of the type of the parameter at Java position `index`
    /// (`TypeChecker.isValueSubtypeOf(value, getParameterTypeByPos(index))`), else Java's
    /// `TypeChecker.type(value)` and the parameter's type, as their `toString` prints them.
    fn check_parameter<'v>(&self, index: usize, value: Value<'v>) -> Option<(String, String)>;

    /// The same for the return type (`getReturnType()`).
    fn check_return<'v>(&self, value: Value<'v>) -> Option<(String, String)>;
}

/// The static types of the functions of the file being compiled.
pub trait JavaFunctionTypes {
    /// The type of the `def` whose name, or the `lambda` whose keyword, starts at byte offset
    /// `declaration_offset` of the file (Java `StarlarkFunction.getLocation`); `None` when the
    /// function has none (Java: `getFunctionType()` null, or not a `CallableType`).
    fn function_type(&self, declaration_offset: u32) -> Option<Arc<dyn JavaFunctionType>>;
}

/// Java `thread.getSemantics().getBool(EXPERIMENTAL_STARLARK_TYPE_CHECKING)` for the running
/// evaluation (false when the embedder installed no reader or does not know the key).
pub(crate) fn java_type_checking_enabled() -> bool {
    crate::values::unpack::java_semantics_flag(EXPERIMENTAL_STARLARK_TYPE_CHECKING)
        .unwrap_or(false)
}

/// Java: net/starlark/java/eval/Eval.java:192 Eval.newFunction
pub(crate) fn default_value_error(function: &str, param: &str, got: &str, want: &str) -> crate::Error {
    crate::Error::new_other(anyhow::anyhow!(
        "{function}(): parameter '{param}' has default value of type '{got}', declares '{want}'"
    ))
}

/// Java: net/starlark/java/eval/StarlarkFunction.java:555 StarlarkFunction.ArgumentProcessor.call
pub(crate) fn argument_error(function: &str, param: &str, got: &str, want: &str) -> crate::Error {
    crate::Error::new_other(anyhow::anyhow!(
        "in call to {function}(), parameter '{param}' got value of type '{got}', want '{want}'"
    ))
}

/// Java: net/starlark/java/eval/StarlarkFunction.java:584 StarlarkFunction.ArgumentProcessor.call
pub(crate) fn return_error(function: &str, got: &str, want: &str) -> crate::Error {
    crate::Error::new_other(anyhow::anyhow!(
        "{function}(): returns value of type '{got}', declares '{want}'"
    ))
}
