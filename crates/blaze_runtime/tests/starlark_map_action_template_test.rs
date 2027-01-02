//! Port of `src/test/java/com/google/devtools/build/lib/starlark/StarlarkMapActionTemplateTest.java`
//! (`ctx.actions.map_directory`), on the in-process build fixture.
//!
//! PORT: `assertTreeBuilt` reads the tree under the target configuration's `bin` directory of
//! the fixture's exec root (`bazel-out/k8-fastbuild/bin`); `getGeneratingAction` of an expanded
//! tree file artifact has no fixture accessor yet, so the three tests that read expanded actions
//! are ignored. `SkyframeExecutorTestHelper.process` (serialization checks) is not ported.

use blaze_buildtool_testing::BuildIntegrationTestCase;

const BUILD: &str = r#"load(":my_rule.bzl", "my_rule")
my_rule(name = "target", data = ":data.txt", data2 = ":data2.txt", tool = ":genrule_tool")
genrule(
    name = "genrule_tool",
    outs = ["tool"],
    executable = True,
    cmd = "echo 'cat $$@ > $$1' > $@",
)
"#;

const MY_RULE: &str = r#"load(":rule_def.bzl", "rule_impl")
my_rule = rule(
    implementation = rule_impl,
    attrs = {
        "append_data": attr.bool(default = True),
        "data": attr.label(allow_single_file = True),
        "data2": attr.label(allow_single_file = True),
        "tool": attr.label(cfg = "exec", executable = True),
    },
)
"#;

const HELPERS: &str = r#"def create_seed_dir(ctx, dir_name, start, end):
    input_dir = ctx.actions.declare_directory(ctx.attr.name + "_" + dir_name)
    ctx.actions.run_shell(
        mnemonic = "SeedData",
        outputs = [input_dir],
        command = "for i in {%d..%d}; do echo $i > %s/%s_f$i; done" % (
            start, end, input_dir.path, dir_name
        ),
    )
    return input_dir

def unused_impl(template_ctx, **kwargs):
    pass

def simple_map_impl(template_ctx, input_directories, output_directories, tools, **kwargs):
    for f1 in input_directories["input_dir"].children:
        o1 = template_ctx.declare_file(
            f1.basename + ".out", directory = output_directories["output_dir"])
        args = template_ctx.args()
        args.add_all([o1, f1])
        template_ctx.run(
            inputs = [f1],
            outputs = [o1],
            executable = tools["tool"],
            arguments = [args],
        )

def append_data_impl(
        template_ctx,
        input_directories,
        output_directories,
        additional_inputs,
        tools,
        additional_params):
    data = additional_inputs["data"]
    for f1 in input_directories["input_dir"].children:
        o1 = template_ctx.declare_file(
            f1.basename + ".out", directory = output_directories["output_dir"])
        args = template_ctx.args()
        args.add_all([o1, f1])
        if additional_params["append_data"]:
            args.add(data)
        template_ctx.run(
            inputs = [f1, data],
            outputs = [o1],
            executable = tools["tool"],
            arguments = [args],
        )

def zip_and_combine_impl(
        template_ctx,
        input_directories,
        output_directories,
        tools,
        **kwargs):
    input_dir1 = input_directories["input_dir1"]
    input_dir2 = input_directories["input_dir2"]
    for f1, f2 in zip(input_dir1.children, input_dir2.children):
        o1 = template_ctx.declare_file(
            f1.basename + "_" + f2.basename + ".out",
            directory = output_directories["output_dir"])
        args = template_ctx.args()
        args.add_all([o1, f1, f2])
        template_ctx.run(
            inputs = [f1, f2],
            outputs = [o1],
            executable = tools["tool"],
            arguments = [args],
        )

def split_directory_impl(
        template_ctx,
        input_directories,
        output_directories,
        tools,
        **kwargs):
    input_dir = input_directories["input_dir"]
    for i, f1 in enumerate(input_dir.children):
        output_dir_key = "output_dir1" if i % 2 == 0 else "output_dir2"
        o1 = template_ctx.declare_file(
            f1.basename + ".out",
            directory = output_directories[output_dir_key])
        args = template_ctx.args()
        args.add_all([o1, f1])
        template_ctx.run(
            inputs = [f1],
            outputs = [o1],
            executable = tools["tool"],
            arguments = [args],
        )
"#;

const SIMPLE: &str = r#"load(":helpers.bzl", "create_seed_dir", "append_data_impl")

def rule_impl(ctx):
    input_dir = create_seed_dir(ctx, "input_dir", 1, 3)
    output_dir = ctx.actions.declare_directory(ctx.attr.name + "_output_dir")
    ctx.actions.map_directory(
        implementation = append_data_impl,
        input_directories = {
            "input_dir": input_dir,
        },
        output_directories = {
            "output_dir": output_dir,
        },
        tools = {
            "tool": ctx.attr.tool.files_to_run,
        },
        additional_params = {
            "append_data": ctx.attr.append_data,
        },
        additional_inputs = {
            "data": ctx.file.data,
        },
    )
    return [DefaultInfo(files = depset([output_dir]))]
"#;

const MULTI_IN: &str = r#"load(":helpers.bzl", "create_seed_dir", "zip_and_combine_impl")

def rule_impl(ctx):
    input_dir1 = create_seed_dir(ctx, "input_dir1", 1, 3)
    input_dir2 = create_seed_dir(ctx, "input_dir2", 4, 6)
    output_dir = ctx.actions.declare_directory(ctx.attr.name + "_output_dir")
    ctx.actions.map_directory(
        implementation = zip_and_combine_impl,
        input_directories = {
            "input_dir1": input_dir1,
            "input_dir2": input_dir2,
        },
        output_directories = {
            "output_dir": output_dir,
        },
        tools = {
            "tool": ctx.attr.tool.files_to_run,
        },
    )
    return [DefaultInfo(files = depset([output_dir]))]
"#;

const MULTI_OUT: &str = r#"load(":helpers.bzl", "create_seed_dir", "split_directory_impl")

def rule_impl(ctx):
    input_dir = create_seed_dir(ctx, "input_dir", 1, 4)
    output_dir1 = ctx.actions.declare_directory(ctx.attr.name + "_output_dir1")
    output_dir2 = ctx.actions.declare_directory(ctx.attr.name + "_output_dir2")
    ctx.actions.map_directory(
        implementation = split_directory_impl,
        input_directories = {
            "input_dir": input_dir,
        },
        output_directories = {
            "output_dir1": output_dir1,
            "output_dir2": output_dir2,
        },
        tools = {
            "tool": ctx.attr.tool.files_to_run,
        },
    )
    return [DefaultInfo(files = depset([output_dir1, output_dir2]))]
"#;

const CHAINED: &str = r#"load(":helpers.bzl", "create_seed_dir", "append_data_impl", "zip_and_combine_impl")

def rule_impl(ctx):
    input_dir = create_seed_dir(ctx, "input_dir1", 1, 3)
    output_dir = ctx.actions.declare_directory(ctx.attr.name + "_output_dir")
    ctx.actions.map_directory(
        implementation = append_data_impl,
        input_directories = {
            "input_dir": input_dir,
        },
        output_directories = {
            "output_dir": output_dir,
        },
        tools = {
            "tool": ctx.attr.tool.files_to_run,
        },
        additional_params = {
            "append_data": ctx.attr.append_data,
        },
        additional_inputs = {
            "data": ctx.file.data,
        },
    )
    input_dir2 = create_seed_dir(ctx, "input_dir2", 4, 6)
    output_dir2 = ctx.actions.declare_directory(ctx.attr.name + "_output_dir2")
    ctx.actions.map_directory(
        implementation = zip_and_combine_impl,
        input_directories = {
            "input_dir1": output_dir,
            "input_dir2": input_dir2,
        },
        output_directories = {
            "output_dir": output_dir2,
        },
        tools = {
            "tool": ctx.attr.tool.files_to_run,
        },
    )
    return [DefaultInfo(files = depset([output_dir, output_dir2]))]
"#;

const EXEC_REQ: &str = r#"load(":helpers.bzl", "create_seed_dir", "simple_map_impl")

def rule_impl(ctx):
    input_dir = create_seed_dir(ctx, "input_dir", 1, 3)
    output_dir = ctx.actions.declare_directory(ctx.attr.name + "_output_dir")
    ctx.actions.map_directory(
        implementation = simple_map_impl,
        input_directories = {
            "input_dir": input_dir,
        },
        output_directories = {
            "output_dir": output_dir,
        },
        tools = {
            "tool": ctx.attr.tool.files_to_run,
        },
        execution_requirements = {
            "local": "1",
        }
    )
    return [DefaultInfo(files = depset([output_dir]))]
"#;

const ACTION_ENV: &str = r#"load(":helpers.bzl", "create_seed_dir", "simple_map_impl")

def rule_impl(ctx):
    input_dir = create_seed_dir(ctx, "input_dir", 1, 3)
    output_dir = ctx.actions.declare_directory(ctx.attr.name + "_output_dir")
    ctx.actions.map_directory(
        implementation = simple_map_impl,
        input_directories = {
            "input_dir": input_dir,
        },
        output_directories = {
            "output_dir": output_dir,
        },
        tools = {
            "tool": ctx.attr.tool.files_to_run,
        },
        env = {
            "SOME_ENV": "ENV_VALUE",
        }
    )
    return [DefaultInfo(files = depset([output_dir]))]
"#;

const RESOURCE_SET: &str = r#"load(":helpers.bzl", "create_seed_dir", "simple_map_impl")

def resource_set(_os, _inputs_size):
    return {"cpu": 3, "memory": 768}

def rule_impl(ctx):
    input_dir = create_seed_dir(ctx, "input_dir", 1, 3)
    output_dir = ctx.actions.declare_directory(ctx.attr.name + "_output_dir")
    ctx.actions.map_directory(
        implementation = simple_map_impl,
        input_directories = {
            "input_dir": input_dir,
        },
        output_directories = {
            "output_dir": output_dir,
        },
        tools = {
            "tool": ctx.attr.tool.files_to_run,
        },
        resource_set = resource_set,
    )
    return [DefaultInfo(files = depset([output_dir]))]
"#;

const ALLOWED_PARAMS: &str = r#"load(":helpers.bzl", "create_seed_dir", "simple_map_impl")

def rule_impl(ctx):
    input_dir = create_seed_dir(ctx, "input_dir", 1, 3)
    output_dir = ctx.actions.declare_directory(ctx.attr.name + "_output_dir")
    ctx.actions.map_directory(
        implementation = simple_map_impl,
        input_directories = {
            "input_dir": input_dir,
        },
        output_directories = {
            "output_dir": output_dir,
        },
        tools = {
            "tool": ctx.attr.tool.files_to_run,
        },
        additional_params = {
            "some_key": %s,
        },
    )
    return [DefaultInfo(files = depset([output_dir]))]
"#;

const DISALLOWED_PARAMS: &str = r#"load(":helpers.bzl", "create_seed_dir", "unused_impl")

def rule_impl(ctx):
    input_dir = create_seed_dir(ctx, "input_dir", 1, 3)
    output_dir = ctx.actions.declare_directory(ctx.attr.name + "_output_dir")
    ctx.actions.map_directory(
        implementation = unused_impl,
        input_directories = {
            "input_dir": input_dir,
        },
        output_directories = {
            "output_dir": output_dir,
        },
        tools = {
            "tool": ctx.attr.tool.files_to_run,
        },
        additional_params = {
            "some_key": %s,
        },
    )
    return [DefaultInfo(files = depset([output_dir]))]
"#;

const EMPTY_DIRS: &str = r#"load(":helpers.bzl", "create_seed_dir", "unused_impl")

def rule_impl(ctx):
    input_dir = create_seed_dir(ctx, "input_dir", 1, 3)
    output_dir = ctx.actions.declare_directory(ctx.attr.name + "_output_dir")
    ctx.actions.map_directory(
        implementation = unused_impl,
        input_directories = %s,
        output_directories = %s,
        tools = {
            "tool": ctx.attr.tool.files_to_run,
        },
    )
    return [DefaultInfo(files = depset([output_dir]))]
"#;

const FAILING: &str = r#"load(":helpers.bzl", "create_seed_dir")

def failing_impl(template_ctx, **kwargs):
    fail("This is a test failure.")

def rule_impl(ctx):
        input_dir = create_seed_dir(ctx, "input_dir", 1, 3)
        output_dir = ctx.actions.declare_directory(ctx.attr.name + "_output_dir")
        ctx.actions.map_directory(
            implementation = failing_impl,
            input_directories = {
                "input_dir": input_dir,
            },
            output_directories = {
                "output_dir": output_dir,
            },
            tools = {
                "tool": ctx.attr.tool.files_to_run,
            },
        )
        return [DefaultInfo(files = depset([output_dir]))]
"#;

const NON_OUTPUT_DIR: &str = r#"load(":helpers.bzl", "create_seed_dir")

def wrong_declare_file_impl(template_ctx, input_directories, **kwargs):
    template_ctx.declare_file("child", directory = input_directories["input_dir"].directory)

def rule_impl(ctx):
    input_dir = create_seed_dir(ctx, "input_dir", 1, 3)
    output_dir = ctx.actions.declare_directory(ctx.attr.name + "_output_dir")
    ctx.actions.map_directory(
        implementation = wrong_declare_file_impl,
        input_directories = {
            "input_dir": input_dir,
        },
        output_directories = {
            "output_dir": output_dir,
        },
        tools = {
            "tool": ctx.attr.tool.files_to_run,
        },
    )
    return [DefaultInfo(files = depset([output_dir]))]
"#;

const CONFLICT_SAME_DIR: &str = r#"load(":helpers.bzl", "create_seed_dir")

def conflict_impl(template_ctx, output_directories, tools, **kwargs):
    output_dir = output_directories["output_dir"]
    for i in range(2):
        o1 = template_ctx.declare_file("child", directory = output_dir)
        template_ctx.run(
            inputs = [],
            outputs = [o1],
            executable = tools["tool"],
        )

def rule_impl(ctx):
    input_dir = create_seed_dir(ctx, "input_dir", 1, 3)
    output_dir = ctx.actions.declare_directory(ctx.attr.name + "_output_dir")
    ctx.actions.map_directory(
        implementation = conflict_impl,
        input_directories = {
            "input_dir": input_dir,
        },
        output_directories = {
            "output_dir": output_dir,
        },
        tools = {
            "tool": ctx.attr.tool.files_to_run,
        },
    )
    return [DefaultInfo(files = depset([output_dir]))]
"#;

const CONFLICT_OTHER: &str = r#"load(":helpers.bzl", "create_seed_dir")

def conflict_impl(
        template_ctx,
        input_directories,
        output_directories,
        tools,
        additional_inputs,
        **kwargs):
    output_dir = output_directories["output_dir"]
    input_dir = input_directories["input_dir"]
    tool = tools["tool"]
    some_file = additional_inputs["some_file"]
    template_ctx.run(
        inputs = [],
        outputs = [%s],
        executable = tools["tool"],
        progress_message = "some conflicting action",
    )

def rule_impl(ctx):
    input_dir = create_seed_dir(ctx, "input_dir", 1, 3)
    output_dir = ctx.actions.declare_directory(ctx.attr.name + "_output_dir")
    some_file = ctx.actions.declare_file("some_file")
    ctx.actions.write(output = some_file, content = "some content")
    ctx.actions.map_directory(
        implementation = conflict_impl,
        input_directories = {
            "input_dir": input_dir,
        },
        output_directories = {
            "output_dir": output_dir,
        },
        tools = {
            "tool": ctx.attr.tool.files_to_run,
        },
        additional_inputs = {
            "some_file": some_file,
        },
    )
    return [DefaultInfo(files = depset([output_dir]))]
"#;

const NON_NONE: &str = r#"load(":helpers.bzl", "create_seed_dir")

def non_none_impl(template_ctx, input_directories, **kwargs):
    return %s

def rule_impl(ctx):
    input_dir = create_seed_dir(ctx, "input_dir", 1, 3)
    output_dir = ctx.actions.declare_directory(ctx.attr.name + "_output_dir")
    ctx.actions.map_directory(
        implementation = non_none_impl,
        input_directories = {
            "input_dir": input_dir,
        },
        output_directories = {
            "output_dir": output_dir,
        },
        tools = {
            "tool": ctx.attr.tool.files_to_run,
        },
    )
    return [DefaultInfo(files = depset([output_dir]))]
"#;

const NON_TOP_LEVEL: &str = r#"load(":helpers.bzl", "create_seed_dir")

def rule_impl(ctx):
    def non_top_level_impl(template_ctx, **kwargs):
        pass

    lambda_impl = lambda template_ctx, **kwargs: None

    input_dir = create_seed_dir(ctx, "input_dir", 1, 3)
    output_dir = ctx.actions.declare_directory(ctx.attr.name + "_output_dir")
    ctx.actions.map_directory(
        implementation = %s,
        input_directories = {
            "input_dir": input_dir,
        },
        output_directories = {
            "output_dir": output_dir,
        },
        tools = {
            "tool": ctx.attr.tool.files_to_run,
        },
    )
    return [DefaultInfo(files = depset([output_dir]))]
"#;

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkMapActionTemplateTest.java:48 StarlarkMapActionTemplateTest.setUp
fn set_up() -> BuildIntegrationTestCase {
    let mut t = BuildIntegrationTestCase::new();
    t.add_options(&["--experimental_allow_map_directory"]);
    t.write("test/BUILD", &[BUILD]);
    t.write("test/my_rule.bzl", &[MY_RULE]);
    t.write("test/helpers.bzl", &[HELPERS]);
    t.write("test/data.txt", &["some data"]);
    t.write("test/data2.txt", &["other data"]);
    t
}

/// `assertTreeBuilt(rootRelativePath)`: the tree artifact's directory under the target
/// configuration's output directory.
fn assert_tree_built(t: &BuildIntegrationTestCase, root_relative_path: &str) -> std::path::PathBuf {
    let host_cpu = if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "k8"
    };
    let tree = t
        .get_output_base()
        .join(format!("execroot/_main/bazel-out/{host_cpu}-fastbuild/bin"))
        .join(root_relative_path);
    assert!(tree.is_dir(), "tree artifact {} not built", tree.display());
    tree
}

/// The tree artifact `assertTreeBuilt(rootRelativePath)` returns: the artifact of that path among
/// `getArtifacts("//test:target")`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkMapActionTemplateTest.java:861 StarlarkMapActionTemplateTest.assertTreeBuilt
fn output_tree(t: &BuildIntegrationTestCase, root_relative_path: &str) -> blaze_actions::Artifact {
    t.get_artifacts("//test:target")
        .into_iter()
        .find(|a| a.get_root_relative_path_string() == root_relative_path)
        .unwrap_or_else(|| panic!("no artifact {root_relative_path}"))
}

/// `getTreeFileArtifact(tree, relativeFilePath, actionIndex)`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkMapActionTemplateTest.java:871 StarlarkMapActionTemplateTest.getTreeFileArtifact
fn get_tree_file_artifact(
    tree: &blaze_actions::Artifact,
    relative_file_path: &str,
    action_index: i32,
) -> blaze_actions::Artifact {
    // The actionIndex of the ActionTemplateExpansionKey should correspond to the actionIndex of the
    // StarlarkMapActionTemplate instance.
    let blaze_actions::ArtifactOwner::ActionLookupKey(owner) = tree.get_artifact_owner() else {
        panic!("the tree's owner is an ActionLookupKey");
    };
    let key = blaze_actions::ActionLookupKeyRef::new(
        blaze_sky_exec::action_template_expansion_value::ActionTemplateExpansionValue::key(
            owner,
            tree.get_generating_action_key().get_action_index(),
        ),
    );
    let tree_file_artifact = blaze_actions::Artifact::create_template_expansion_output(
        tree,
        blaze_vfs::PathFragment::create(relative_file_path),
        key.clone(),
    );
    // OTOH, the actionIndex of the TreeFileArtifact's ActionLookupData should correspond to the
    // actionIndex of the action (created with template_ctx) that generated the file.
    tree_file_artifact
        .set_generating_action_key(blaze_actions::ActionLookupData::create(key, action_index));
    tree_file_artifact
}

/// `(SpawnAction) getGeneratingAction(artifact)`.
fn generating_spawn_action(
    t: &BuildIntegrationTestCase,
    artifact: &blaze_actions::Artifact,
) -> blaze_actions::ActionRef {
    t.get_generating_action(artifact)
        .unwrap_or_else(|| panic!("no generating action of {artifact}"))
}

fn spawn_action(
    action: &blaze_actions::ActionRef,
) -> &blaze_actions::analysis::actions::spawn_action::SpawnAction {
    action
        .as_any()
        .downcast_ref::<blaze_actions::analysis::actions::spawn_action::SpawnAction>()
        .expect("ClassCastException: SpawnAction")
}

/// `assertTreeContainsFileWithContents(tree, relativePath, lines...)`.
fn assert_tree_contains_file_with_contents(
    tree: &std::path::Path,
    relative_path: &str,
    lines: &[&str],
) {
    let path = tree.join(relative_path);
    let contents = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    // new String(FileSystemUtils.readContentAsLatin1(path)): each expected string is contained.
    let actual_contents = blaze_util::string_encoding::latin1_decode(&contents);
    for expected in lines {
        assert!(
            actual_contents.contains(expected),
            "{} does not contain {expected:?}: {actual_contents:?}",
            path.display()
        );
    }
}

fn err(t: &BuildIntegrationTestCase) -> String {
    t.out_err().err_as_latin1()
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkMapActionTemplateTest.java:176 StarlarkMapActionTemplateTest.doSimpleMappingWithAdditionalInputsAndParams
#[test]
fn do_simple_mapping_with_additional_inputs_and_params() {
    let mut t = set_up();
    t.write("test/rule_def.bzl", &[SIMPLE]);
    assert!(
        t.build_target(&["//test:target"]).is_success(),
        "{}",
        err(&t)
    );
    let output_tree = assert_tree_built(&t, "test/target_output_dir");
    assert_tree_contains_file_with_contents(&output_tree, "input_dir_f1.out", &["1", "some data"]);
    assert_tree_contains_file_with_contents(&output_tree, "input_dir_f2.out", &["2", "some data"]);
    assert_tree_contains_file_with_contents(&output_tree, "input_dir_f3.out", &["3", "some data"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkMapActionTemplateTest.java:214 StarlarkMapActionTemplateTest.multipleInputDirectories
#[test]
fn multiple_input_directories() {
    let mut t = set_up();
    t.write("test/rule_def.bzl", &[MULTI_IN]);
    assert!(
        t.build_target(&["//test:target"]).is_success(),
        "{}",
        err(&t)
    );
    let output_tree = assert_tree_built(&t, "test/target_output_dir");
    assert_tree_contains_file_with_contents(
        &output_tree,
        "input_dir1_f1_input_dir2_f4.out",
        &["1", "4"],
    );
    assert_tree_contains_file_with_contents(
        &output_tree,
        "input_dir1_f2_input_dir2_f5.out",
        &["2", "5"],
    );
    assert_tree_contains_file_with_contents(
        &output_tree,
        "input_dir1_f3_input_dir2_f6.out",
        &["3", "6"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkMapActionTemplateTest.java:248 StarlarkMapActionTemplateTest.multipleOutputDirectories
#[test]
fn multiple_output_directories() {
    let mut t = set_up();
    t.write("test/rule_def.bzl", &[MULTI_OUT]);
    assert!(
        t.build_target(&["//test:target"]).is_success(),
        "{}",
        err(&t)
    );
    let output_tree1 = assert_tree_built(&t, "test/target_output_dir1");
    assert_tree_contains_file_with_contents(&output_tree1, "input_dir_f1.out", &["1"]);
    assert_tree_contains_file_with_contents(&output_tree1, "input_dir_f3.out", &["3"]);
    let output_tree2 = assert_tree_built(&t, "test/target_output_dir2");
    assert_tree_contains_file_with_contents(&output_tree2, "input_dir_f2.out", &["2"]);
    assert_tree_contains_file_with_contents(&output_tree2, "input_dir_f4.out", &["4"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkMapActionTemplateTest.java:284 StarlarkMapActionTemplateTest.outputDirectoriesCanBeChainedToSubsequentMapDirectoryCalls
#[test]
fn output_directories_can_be_chained_to_subsequent_map_directory_calls() {
    let mut t = set_up();
    t.write("test/rule_def.bzl", &[CHAINED]);
    assert!(
        t.build_target(&["//test:target"]).is_success(),
        "{}",
        err(&t)
    );
    let output_tree = assert_tree_built(&t, "test/target_output_dir");
    assert_tree_contains_file_with_contents(&output_tree, "input_dir1_f1.out", &["1", "some data"]);
    assert_tree_contains_file_with_contents(&output_tree, "input_dir1_f2.out", &["2", "some data"]);
    assert_tree_contains_file_with_contents(&output_tree, "input_dir1_f3.out", &["3", "some data"]);

    assert!(
        t.build_target(&["//test:target"]).is_success(),
        "{}",
        err(&t)
    );
    let output_tree2 = assert_tree_built(&t, "test/target_output_dir2");
    assert_tree_contains_file_with_contents(
        &output_tree2,
        "input_dir1_f1.out_input_dir2_f4.out",
        &["1", "some data", "4"],
    );
    assert_tree_contains_file_with_contents(
        &output_tree2,
        "input_dir1_f2.out_input_dir2_f5.out",
        &["2", "some data", "5"],
    );
    assert_tree_contains_file_with_contents(
        &output_tree2,
        "input_dir1_f3.out_input_dir2_f6.out",
        &["3", "some data", "6"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkMapActionTemplateTest.java:346 StarlarkMapActionTemplateTest.executionRequirementsPropagatedToExpandedActions
#[test]
fn execution_requirements_propagated_to_expanded_actions() {
    let mut t = set_up();
    t.write("test/rule_def.bzl", &[EXEC_REQ]);
    assert!(
        t.build_target(&["//test:target"]).is_success(),
        "{}",
        err(&t)
    );
    assert_tree_built(&t, "test/target_output_dir");
    let output_tree = output_tree(&t, "test/target_output_dir");
    for (index, name) in ["input_dir_f1.out", "input_dir_f2.out", "input_dir_f3.out"]
        .into_iter()
        .enumerate()
    {
        let tree_file_artifact = get_tree_file_artifact(&output_tree, name, index as i32);
        let action = generating_spawn_action(&t, &tree_file_artifact);
        let spawn_action = spawn_action(&action);
        assert_eq!(
            blaze_actions::Action::get_execution_info(spawn_action)
                .get("local")
                .map(String::as_str),
            Some("1"),
            "{name}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkMapActionTemplateTest.java:387 StarlarkMapActionTemplateTest.actionEnvironmentPropagatedToExpandedActions
#[test]
fn action_environment_propagated_to_expanded_actions() {
    let mut t = set_up();
    t.write("test/rule_def.bzl", &[ACTION_ENV]);
    assert!(
        t.build_target(&["//test:target"]).is_success(),
        "{}",
        err(&t)
    );
    assert_tree_built(&t, "test/target_output_dir");
    let output_tree = output_tree(&t, "test/target_output_dir");
    for (index, name) in ["input_dir_f1.out", "input_dir_f2.out", "input_dir_f3.out"]
        .into_iter()
        .enumerate()
    {
        let tree_file_artifact = get_tree_file_artifact(&output_tree, name, index as i32);
        let action = generating_spawn_action(&t, &tree_file_artifact);
        let spawn_action = spawn_action(&action);
        assert_eq!(
            blaze_actions::Action::get_environment(spawn_action)
                .get_fixed_env()
                .get("SOME_ENV")
                .map(String::as_str),
            Some("ENV_VALUE"),
            "{name}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkMapActionTemplateTest.java:428 StarlarkMapActionTemplateTest.resourceSetPropagatedToExpandedActions
#[test]
fn resource_set_propagated_to_expanded_actions() {
    let mut t = set_up();
    t.write("test/rule_def.bzl", &[RESOURCE_SET]);
    assert!(
        t.build_target(&["//test:target"]).is_success(),
        "{}",
        err(&t)
    );
    assert_tree_built(&t, "test/target_output_dir");
    let output_tree = output_tree(&t, "test/target_output_dir");
    for index in 0..3 {
        let output = get_tree_file_artifact(
            &output_tree,
            &format!("input_dir_f{}.out", index + 1),
            index,
        );
        let action = generating_spawn_action(&t, &output);
        let spawn_action = spawn_action(&action);
        let resource_set = spawn_action
            .get_resource_set_builder()
            .expect("a resource_set builder")
            .build_resource_set(blaze_shell::util::os::OS::Darwin, 2)
            .expect("buildResourceSet");
        // ResourceSet.create(768, 3, 0)
        assert_eq!(
            resource_set,
            blaze_actions::analysis::actions::spawn_action::ResourceSet {
                memory_mb: 768.0,
                cpu_usage: 3.0,
                extra_resource_usage: indexmap::IndexMap::new(),
                local_test_count: 0,
            }
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkMapActionTemplateTest.java:469 StarlarkMapActionTemplateTest.allowedAdditionalParams
#[test]
fn allowed_additional_params() {
    for value in ["1", "True", "\"some string\""] {
        let mut t = set_up();
        t.write("test/rule_def.bzl", &[&ALLOWED_PARAMS.replace("%s", value)]);
        assert!(
            t.build_target(&["//test:target"]).is_success(),
            "{value}: {}",
            err(&t)
        );
        let output_tree = assert_tree_built(&t, "test/target_output_dir");
        assert_tree_contains_file_with_contents(&output_tree, "input_dir_f1.out", &["1"]);
        assert_tree_contains_file_with_contents(&output_tree, "input_dir_f2.out", &["2"]);
        assert_tree_contains_file_with_contents(&output_tree, "input_dir_f3.out", &["3"]);
    }
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkMapActionTemplateTest.java:513 StarlarkMapActionTemplateTest.disallowedAdditionalParams
#[test]
fn disallowed_additional_params() {
    for (value, error_type) in [
        ("[]", "list"),
        ("(1, 2)", "tuple"),
        ("ctx.file.data", "File"),
        ("depset()", "depset"),
        ("{}", "dict"),
        ("set()", "set"),
    ] {
        let mut t = set_up();
        t.write(
            "test/rule_def.bzl",
            &[&DISALLOWED_PARAMS.replace("%s", value)],
        );
        assert!(!t.build_target(&["//test:target"]).is_success());
        let expected = format!(
            "Expected one of [bool, int, string]; but got {error_type} in \
             additional_params['some_key']"
        );
        assert!(err(&t).contains(&expected), "{value}: {}", err(&t));
    }
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkMapActionTemplateTest.java:555 StarlarkMapActionTemplateTest.emptyInputOrOutputDirectoriesNotAllowed
#[test]
fn empty_input_or_output_directories_not_allowed() {
    for (inputs, outputs, error_type) in [
        ("{\"input_dir\": input_dir}", "{}", "output"),
        ("{}", "{\"output_dir\": output_dir}", "input"),
    ] {
        let mut t = set_up();
        let text = EMPTY_DIRS
            .replacen("%s", inputs, 1)
            .replacen("%s", outputs, 1);
        t.write("test/rule_def.bzl", &[&text]);
        assert!(!t.build_target(&["//test:target"]).is_success());
        let expected = format!("actions.map_directory() requires at least one {error_type}.");
        assert!(err(&t).contains(&expected), "{}", err(&t));
    }
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkMapActionTemplateTest.java:586 StarlarkMapActionTemplateTest.failingImplementation
#[test]
fn failing_implementation() {
    let mut t = set_up();
    t.write("test/rule_def.bzl", &[FAILING]);
    assert!(!t.build_target(&["//test:target"]).is_success());
    assert!(err(&t).contains("This is a test failure."), "{}", err(&t));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkMapActionTemplateTest.java:620 StarlarkMapActionTemplateTest.cannotDeclareFileInNonOutputDirectory
#[test]
fn cannot_declare_file_in_non_output_directory() {
    let mut t = set_up();
    t.write("test/rule_def.bzl", &[NON_OUTPUT_DIR]);
    assert!(!t.build_target(&["//test:target"]).is_success());
    let e = err(&t);
    let start = e
        .find("Cannot declare file `child` in non-output directory File")
        .unwrap_or_else(|| panic!("{e}"));
    let line_end = e[start..].find('\n').map_or(e.len(), |i| start + i);
    assert!(e[start..line_end].contains("test/target_input_dir"), "{e}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkMapActionTemplateTest.java:656 StarlarkMapActionTemplateTest.actionConflicts_conflictingOutputsInSameDirectory
#[test]
fn action_conflicts_conflicting_outputs_in_same_directory() {
    let mut t = set_up();
    t.write("test/rule_def.bzl", &[CONFLICT_SAME_DIR]);
    assert!(!t.build_target(&["//test:target"]).is_success());
    assert!(
        err(&t).contains(
            "ERROR: file 'test/target_output_dir/child' is generated by these conflicting actions:"
        ),
        "{}",
        err(&t)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkMapActionTemplateTest.java:707 StarlarkMapActionTemplateTest.actionConflicts_conflictingOutputsFromOtherContext
#[test]
fn action_conflicts_conflicting_outputs_from_other_context() {
    for (output, path) in [
        ("input_dir.directory", "test/target_input_dir"),
        (
            "input_dir.children[0]",
            "test/target_input_dir/input_dir_f1",
        ),
        ("output_dir", "test/target_output_dir"),
        ("tool.executable", "test/tool"),
        ("some_file", "test/some_file"),
    ] {
        let mut t = set_up();
        t.write(
            "test/rule_def.bzl",
            &[&CONFLICT_OTHER.replace("%s", output)],
        );
        assert!(!t.build_target(&["//test:target"]).is_success());
        let e = err(&t);
        let prefix = "action 'some conflicting action' has conflicting output '";
        let suffix = "' that is an output of another action, thus causing an action conflict.";
        let start = e.find(prefix).unwrap_or_else(|| panic!("{output}: {e}"));
        let rest = &e[start + prefix.len()..];
        let end = rest.find(suffix).unwrap_or_else(|| panic!("{output}: {e}"));
        assert!(rest[..end].ends_with(path), "{output}: {e}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkMapActionTemplateTest.java:774 StarlarkMapActionTemplateTest.implementationWithNonNoneReturnValueDisallowed
#[test]
fn implementation_with_non_none_return_value_disallowed() {
    for (value, repr) in [
        ("1", "1"),
        ("True", "True"),
        ("[1]", "[1]"),
        ("(1, 2)", "(1, 2)"),
    ] {
        let mut t = set_up();
        t.write("test/rule_def.bzl", &[&NON_NONE.replace("%s", value)]);
        assert!(!t.build_target(&["//test:target"]).is_success());
        let e = err(&t);
        assert!(
            e.contains("actions.map_directory() implementation non_none_impl at ")
                && e.contains(&format!("may not return a non-None value (got {repr})")),
            "{e}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkMapActionTemplateTest.java:817 StarlarkMapActionTemplateTest.nonTopLevelImplementationsDisallowed
#[test]
fn non_top_level_implementations_disallowed() {
    for implementation in ["non_top_level_impl", "lambda_impl"] {
        let mut t = set_up();
        t.write(
            "test/rule_def.bzl",
            &[&NON_TOP_LEVEL.replace("%s", implementation)],
        );
        assert!(!t.build_target(&["//test:target"]).is_success());
        // containsMatch("Error in map_directory: to avoid unintended retention of analysis data
        // structures, the function \(declared at .*/test/rule_def.bzl:.*\) must be declared by
        // a top-level def statement")
        let e = err(&t);
        let prefix = "Error in map_directory: to avoid unintended retention of analysis data \
                      structures, the function (declared at ";
        let start = e
            .find(prefix)
            .unwrap_or_else(|| panic!("{implementation}: {e}"));
        let rest = &e[start + prefix.len()..];
        let end = rest
            .find(") must be declared by a top-level def statement")
            .unwrap_or_else(|| panic!("{implementation}: {e}"));
        assert!(
            rest[..end].contains("/test/rule_def.bzl:"),
            "{implementation}: {e}"
        );
    }
}
