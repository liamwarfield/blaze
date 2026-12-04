def f():
    return sorted([1], reverse = "no", key = (lambda x: x) if str(1) else None)
f()
