def _set_flag_impl(settings, attr):
    return {"//cfg:flag": "changed"}

set_flag = transition(
    implementation = _set_flag_impl,
    inputs = [],
    outputs = ["//cfg:flag"],
)

def _split_impl(settings, attr):
    return {
        "x": {"//cfg:flag": "sx"},
        "y": {"//cfg:flag": "sy"},
    }

split_tr = transition(
    implementation = _split_impl,
    inputs = [],
    outputs = ["//cfg:flag"],
)
