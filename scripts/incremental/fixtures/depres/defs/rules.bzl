load(":tr.bzl", "set_flag", "split_tr")

FlagInfo = provider(fields = ["value"])
AspInfo = provider(fields = ["files"])

def _flag_impl(ctx):
    return [FlagInfo(value = ctx.build_setting_value)]

flag = rule(
    implementation = _flag_impl,
    build_setting = config.string(flag = True),
)

def _plain_impl(ctx):
    return []

plain = rule(implementation = _plain_impl)

def _failing_impl(ctx):
    fail("failing analysis of " + str(ctx.label))

failing = rule(implementation = _failing_impl)

def _leaf_impl(ctx):
    out = ctx.actions.declare_file(ctx.label.name + ".leaf")
    has = ctx.target_platform_has_constraint(ctx.attr._c1[platform_common.ConstraintValueInfo])
    ctx.actions.write(out, "%s flag=%s c1=%s\n" % (ctx.label, ctx.attr._flag[FlagInfo].value, has))
    return [DefaultInfo(files = depset([out]))]

leaf = rule(
    implementation = _leaf_impl,
    attrs = {
        "_flag": attr.label(default = "//cfg:flag"),
        "_c1": attr.label(default = "//plat:c1"),
    },
)

def _tc_impl(ctx):
    return [platform_common.ToolchainInfo(msg = ctx.attr.msg)]

tc_impl = rule(
    implementation = _tc_impl,
    attrs = {"msg": attr.string()},
)

def _asp_impl(target, ctx):
    out = ctx.actions.declare_file(target.label.name + ".asp")
    ctx.actions.write(out, "asp %s\n" % target.label)
    return [AspInfo(files = depset([out]))]

asp = aspect(implementation = _asp_impl)

def _node_impl(ctx):
    tc = ctx.toolchains["//tc:tt"]
    inputs = []
    for d in ctx.attr.target_deps:
        inputs.extend(d[DefaultInfo].files.to_list())
        if AspInfo in d:
            inputs.extend(d[AspInfo].files.to_list())
    for deps in [ctx.attr.split_dep, ctx.attr.starlark_dep]:
        if not deps:
            continue
        if type(deps) != "list":
            deps = [deps]
        for d in deps:
            inputs.extend(d[DefaultInfo].files.to_list())
    inputs.extend(ctx.files.srcs)
    out = ctx.actions.declare_file(ctx.label.name + ".out")
    ctx.actions.run_shell(
        outputs = [out],
        inputs = inputs,
        command = "(echo tc=%s; cat /dev/null %s) > %s" % (
            tc.msg,
            " ".join([f.path for f in inputs]),
            out.path,
        ),
    )
    return [DefaultInfo(files = depset([out]))]

node = rule(
    implementation = _node_impl,
    attrs = {
        "exec_dep": attr.label(cfg = "exec"),
        "target_deps": attr.label_list(aspects = [asp]),
        "none_dep": attr.label(cfg = config.none()),
        "srcs": attr.label_list(allow_files = True),
        "starlark_dep": attr.label(cfg = set_flag),
        "split_dep": attr.label(cfg = split_tr),
    },
    toolchains = ["//tc:tt"],
)
