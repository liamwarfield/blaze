//! SINGLE_EXTENSION's checks after its two lookups (`SingleExtensionFunction`).
//!
//! Java: com/google/devtools/build/lib/bazel/bzlmod/SingleExtensionFunction.java. The function
//! itself, with its lookups of SINGLE_EXTENSION_USAGES and SINGLE_EXTENSION_EVAL, is
//! crates/blaze_repo_rules `bzlmod::single_extension::compute` (this crate is below
//! SINGLE_EXTENSION_USAGES).

use blaze_bzlmod_model::{
    ExternalDepsCode, ExternalDepsException, ModuleExtensionId, ModuleExtensionUsage, ModuleKey,
};
use blaze_cmdline::RepositoryName;
use blaze_options::spelling::SpellChecker;
use blaze_skyframe::{ComputeError, Environment, Transience};
use indexmap::IndexMap;

use super::keys::SingleExtensionValue;
use super::throw;

/// `new SingleExtensionFunctionException(cause, transience)`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/SingleExtensionFunction.java:113 SingleExtensionFunction.SingleExtensionFunctionException.<init>
fn single_extension_function_exception(
    cause: ExternalDepsException,
    transience: Transience,
) -> ComputeError {
    throw(cause, transience)
}

/// The body of `SingleExtensionFunction.compute` after its two lookups: reports the fixup
/// warning and checks the imports and repo overrides of the usages.
// Java: com/google/devtools/build/lib/bazel/bzlmod/SingleExtensionFunction.java:51 SingleExtensionFunction.compute
pub fn check_single_extension(
    extension_id: &ModuleExtensionId,
    eval_only_value: &SingleExtensionValue,
    extension_usages: &IndexMap<ModuleKey, ModuleExtensionUsage>,
    repo_overrides: &IndexMap<String, RepositoryName>,
    env: &mut Environment<'_>,
) -> Result<(), ComputeError> {
    // SingleExtensionEvalFunction doesn't handle the fixup warning so that bazel mod tidy doesn't
    // show it.
    if let Some(fixup) = &eval_only_value.fixup {
        env.listener().handle(&fixup.warning);
    }

    // Check that all imported repos have actually been generated.
    for usage in extension_usages.values() {
        for proxy in &usage.proxies {
            for (local_name, exported_name) in &proxy.imports {
                if !eval_only_value
                    .generated_repo_specs
                    .contains_key(exported_name)
                    && !repo_overrides.contains_key(exported_name)
                {
                    return Err(single_extension_function_exception(
                        ExternalDepsException::with_message(
                            ExternalDepsCode::InvalidExtensionImport,
                            format!(
                                "module extension {} does not generate repository \"{}\", yet it \
                                 is imported as \"{}\" in the usage at {}{}",
                                extension_id,
                                exported_name,
                                local_name,
                                proxy.location,
                                SpellChecker::did_you_mean(
                                    exported_name,
                                    eval_only_value.generated_repo_specs.keys()
                                )
                            ),
                        ),
                        Transience::Persistent,
                    ));
                }
            }
        }
    }

    // Check that repo overrides apply as declared.
    for usage in extension_usages.values() {
        for (name, override_) in &usage.repo_overrides {
            let repo_exists = eval_only_value.generated_repo_specs.contains_key(name);
            if repo_exists && !override_.must_exist {
                return Err(single_extension_function_exception(
                    ExternalDepsException::with_message(
                        ExternalDepsCode::InvalidExtensionImport,
                        format!(
                            "module extension {} generates repository \"{}\", yet it is injected \
                             via inject_repo() at {}. Use override_repo() instead to override an \
                             existing repository.",
                            extension_id, name, override_.location
                        ),
                    ),
                    Transience::Persistent,
                ));
            } else if !repo_exists && override_.must_exist {
                return Err(single_extension_function_exception(
                    ExternalDepsException::with_message(
                        ExternalDepsCode::InvalidExtensionImport,
                        format!(
                            "module extension {} does not generate repository \"{}\", yet it is \
                             overridden via override_repo() at {}. Use inject_repo() instead to \
                             inject a new repository.",
                            extension_id, name, override_.location
                        ),
                    ),
                    Transience::Persistent,
                ));
            }
        }
    }

    Ok(())
}
