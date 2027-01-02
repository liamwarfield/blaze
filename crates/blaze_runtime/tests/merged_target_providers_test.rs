//! Not a Java test: providers of a merged target (a dependency seen with its aspects) handed to a
//! rule implementation stay valid as long as something holds them.
//!
//! Review round 3 of incremental builds (docs/reviews/2026-12-03-skyframe-i3-round3.md):
//! - S1-D: `d[DefaultInfo]` of a merged target is built on every access on a heap of its own;
//!   kept in a list and read later in the same implementation, it pointed into freed memory
//!   (`'File' value has no field or method 'files'`).
//! - S1-E: the merged `OutputGroupInfo` kept by the dependent in a provider was freed when the
//!   dependent's analysis ended; the next command that read it crashed the server.
//!
//! The fix returns every provider through `Heap::access_owned_frozen_value` (blaze_analysis
//! `configuredtargets::target_value`), so the reading heap, and the module frozen from it, own
//! the provider's heap. The sequence is the reviewer's q4 (also `scripts/incremental/reuse-check
//! --scenario merged-target`); expected contents from the oracle (Bazel 9.3.2). The `pad`
//! allocations make a read of freed memory see other values.

use blaze_buildtool_testing::BuildIntegrationTestCase;

const M_BZL: &str = r#"
def _asp_impl(target, ctx):
    out = ctx.actions.declare_file(target.label.name + ".asp")
    ctx.actions.write(out, "x")
    return [OutputGroupInfo(asp_out = depset([out]))]

asp = aspect(_asp_impl)

G = provider(fields = ["og"])

def _f_impl(ctx):
    out = ctx.actions.declare_file(ctx.label.name + ".txt")
    ctx.actions.write(out, ctx.label.name)
    return [DefaultInfo(files = depset([out])), OutputGroupInfo(base_out = depset([out]))]

f = rule(_f_impl)

def _c_impl(ctx):
    infos = [d[DefaultInfo] for d in ctx.attr.deps]
    pad = [str(i) * 50 for i in range(2000)]
    names = [",".join([x.basename for x in i.files.to_list()]) for i in infos]
    out = ctx.actions.declare_file(ctx.label.name + ".list")
    ctx.actions.write(out, "\n".join(names) + "\n")
    return [DefaultInfo(files = depset([out])), G(og = [d[OutputGroupInfo] for d in ctx.attr.deps])]

c = rule(_c_impl, attrs = {"deps": attr.label_list(aspects = [asp])})

def _e_impl(ctx):
    pad = [str(i) * 50 for i in range(2000)]
    names = [",".join([x.basename for x in og.asp_out.to_list() + og.base_out.to_list()]) for og in ctx.attr.dep[G].og]
    out = ctx.actions.declare_file(ctx.label.name + ".list")
    ctx.actions.write(out, "\n".join(names) + "\n")
    return [DefaultInfo(files = depset([out]))]

e = rule(_e_impl, attrs = {"dep": attr.label()})
"#;

fn m_build() -> String {
    let mut s = String::from("load(\"//m:m.bzl\", \"c\", \"e\", \"f\")\n");
    for i in 1..=6 {
        s += &format!("f(name = \"f{i}\")\n");
    }
    let deps: Vec<String> = (1..=6).map(|i| format!("\":f{i}\"")).collect();
    s += &format!("c(name = \"c\", deps = [{}])\n", deps.join(", "));
    s += "e(name = \"e\", dep = \":c\")\n";
    s
}

fn c_list() -> String {
    (1..=6).map(|i| format!("f{i}.txt\n")).collect()
}

fn e_list() -> String {
    (1..=6).map(|i| format!("f{i}.asp,f{i}.txt\n")).collect()
}

fn output(t: &BuildIntegrationTestCase, root_relative_path: &str) -> String {
    let host_cpu = if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "k8"
    };
    let path = t
        .get_output_base()
        .join(format!("execroot/_main/bazel-out/{host_cpu}-fastbuild/bin"))
        .join(root_relative_path);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn build(t: &mut BuildIntegrationTestCase, targets: &[&str]) {
    let ok = t.build_target(targets).is_success();
    assert!(ok, "{}", t.out_err().err_as_latin1());
}

/// S1-D: `d[DefaultInfo]` of a merged target, kept in a list, read after other allocations.
#[test]
fn default_info_of_a_merged_target_stays_valid_in_the_implementation() {
    let mut t = BuildIntegrationTestCase::new();
    t.write("m/m.bzl", &[M_BZL]);
    t.write("m/BUILD", &[&m_build()]);
    for _ in 0..3 {
        build(&mut t, &["//m:c"]);
        assert_eq!(output(&t, "m/c.list"), c_list());
        // A new analysis of //m:c in the same server.
        t.write("m/BUILD", &[&m_build(), "# edit\n"]);
        build(&mut t, &["//m:c"]);
        assert_eq!(output(&t, "m/c.list"), c_list());
        t.write("m/BUILD", &[&m_build()]);
    }
}

/// S1-E: the merged `OutputGroupInfo` kept in `c`'s provider is read by `e` in a later command.
#[test]
fn merged_provider_kept_by_the_dependent_stays_valid_in_a_later_command() {
    let mut t = BuildIntegrationTestCase::new();
    t.write("m/m.bzl", &[M_BZL]);
    t.write("m/BUILD", &[&m_build()]);
    build(&mut t, &["//m:c"]);
    assert_eq!(output(&t, "m/c.list"), c_list());
    build(&mut t, &["//m:e"]);
    assert_eq!(output(&t, "m/e.list"), e_list());
    t.write("m/BUILD", &[&m_build(), "# edit\n"]);
    build(&mut t, &["//m:c", "//m:e"]);
    assert_eq!(output(&t, "m/c.list"), c_list());
    assert_eq!(output(&t, "m/e.list"), e_list());
}
