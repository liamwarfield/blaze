def m(v):
    print("m", v)
    return v
s = "a b"
def g():
    return s.split(" ")
print(s.split(g()[0], maxsplit = m(1)))
