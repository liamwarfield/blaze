//! An aspect reads `DefaultInfo` of a dependency that has the aspect applied (a merged target):
//! the `DefaultInfo` built for the merged target must stay valid while the aspect uses it.
//!
//! Regression test for the server-mode failure of the upstream shell test
//! `//src/test/shell/integration:aspect_test#test_aspect_default_info_files_generated`
//! ("depset depth ... exceeds limit": the provider's heap was freed while the aspect read it).
//!
//! Java: src/test/shell/integration/aspect_test.sh test_aspect_default_info_files_generated

use blaze_buildtool_testing::BuildIntegrationTestCase;

const DEFS: &str = r#"
def _aspect_impl(target, ctx):
  files = []

  if hasattr(ctx.rule.attr, 'dep') and ctx.rule.attr.dep:
    files.append(ctx.rule.attr.dep[DefaultInfo].files)

  f = ctx.actions.declare_file('from_aspect_on_{}'.format(target.label.name))
  ctx.actions.write(f, 'hi')

  return [DefaultInfo(files=depset(direct = [f], transitive = files))]

my_aspect = aspect(implementation = _aspect_impl, attr_aspects = ['dep'])

def _impl(ctx):
  f = ctx.actions.declare_file('from_rule_{}'.format(ctx.label.name))
  ctx.actions.write(f, 'hi')
  return [DefaultInfo(files=depset([f]))]

my_rule = rule(
  implementation = _impl,
  attrs = {
      "dep": attr.label()
  },
)
"#;

const BUILD: &str = r#"load("//test:defs.bzl", "my_rule")

my_rule(name = 't1', dep = 't2')
my_rule(name = 't2')
"#;

fn assert_nonempty_file(t: &BuildIntegrationTestCase, root_relative_path: &str) {
    let host_cpu = if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "k8"
    };
    let path = t
        .get_output_base()
        .join(format!("execroot/_main/bazel-out/{host_cpu}-fastbuild/bin"))
        .join(root_relative_path);
    let len = std::fs::metadata(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .len();
    assert!(len > 0, "{} is empty", path.display());
}

// Java: src/test/shell/integration/aspect_test.sh test_aspect_default_info_files_generated
#[test]
fn test_aspect_default_info_files_generated() {
    let mut t = BuildIntegrationTestCase::new();
    t.write("test/defs.bzl", &[DEFS]);
    t.write("test/BUILD", &[BUILD]);
    t.add_options(&["--aspects=//test:defs.bzl%my_aspect"]);
    // The same server builds twice: the second build reads the providers of the first one's
    // graph.
    for _ in 0..2 {
        assert!(
            t.build_target(&["//test:t1"]).is_success(),
            "{}",
            t.out_err().err_as_latin1()
        );
        assert_nonempty_file(&t, "test/from_aspect_on_t1");
        assert_nonempty_file(&t, "test/from_rule_t1");
        assert_nonempty_file(&t, "test/from_aspect_on_t2");
        assert_nonempty_file(&t, "test/from_rule_t2");
    }
}
