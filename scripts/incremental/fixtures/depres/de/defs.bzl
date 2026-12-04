def _flag_impl(ctx):
    return []

flag = rule(implementation = _flag_impl, build_setting = config.string(flag = True))

def _tr_flag_impl(settings, attr):
    fail("A failed (reads //de:flag)")

tr_flag = transition(implementation = _tr_flag_impl, inputs = ["//de:flag"], outputs = [])

def _tr_native_impl(settings, attr):
    fail("B failed (native options only)")

tr_native = transition(implementation = _tr_native_impl, inputs = ["//command_line_option:compilation_mode"], outputs = [])

def _split_impl(settings, attr):
    return {
        "a": {"//command_line_option:platforms": "//de:leaf"},
        "b": {"//command_line_option:platforms": "//de:p"},
    }

split_tr = transition(implementation = _split_impl, inputs = [], outputs = ["//command_line_option:platforms"])

def _leaf_impl(ctx):
    return []

leaf = rule(implementation = _leaf_impl)

def _top_impl(ctx):
    return []

two_errors = rule(implementation = _top_impl, attrs = {
    "a_dep": attr.label(cfg = tr_flag),
    "b_dep": attr.label(cfg = tr_native),
})

split_errors = rule(implementation = _top_impl, attrs = {
    "dep": attr.label(cfg = split_tr),
})
