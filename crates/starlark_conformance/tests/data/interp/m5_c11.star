def f():
    return depset([1], transitive = str(1))
f()
