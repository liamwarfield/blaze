load(":defs.bzl", "flag", "leaf", "split_errors", "two_errors")

flag(name = "flag", build_setting_default = "x")

leaf(name = "leaf")

platform(name = "p")

platform(
    name = "pflags",
    flags = ["--bogus_flag_xyz"],
)

two_errors(name = "two", a_dep = ":leaf", b_dep = ":leaf")

split_errors(name = "split", dep = ":leaf")

platform(
    name = "pflags2",
    flags = ["--compilation_mode=dbg"],
)
