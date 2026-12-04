"""A local HTTPS proxy that stands in for oauth2.googleapis.com, for scripts/remote/gauth-probe's
`user` case (an authorized_user key, whose token server is fixed to
https://oauth2.googleapis.com/token in google-auth-library 1.24.1). Nothing leaves the machine:
the oracle's JVM is pointed at this proxy (`-Dhttps.proxyHost/-Dhttps.proxyPort`) and trusts the
throwaway CA that signed this proxy's certificate (`-Djavax.net.ssl.trustStore`).

usage: fake-google-token-proxy.py PORT CERT_PEM KEY_PEM LOG
       fake-google-token-proxy.py help

Accepts `CONNECT host:port`, answers `200 Connection established`, then speaks TLS with the given
certificate and logs the HTTP request inside: the CONNECT line, the request line, the headers in
the order received and the body (form fields in order). It answers every POST with
{"access_token":"user-<n>","expires_in":3600,"scope":"...","token_type":"Bearer"}.
"""
import socket
import ssl
import sys
import threading
import urllib.parse

if len(sys.argv) < 5 or sys.argv[1] in ("help", "-h", "--help"):
    print(__doc__)
    sys.exit(0)
port, cert, key, log = int(sys.argv[1]), sys.argv[2], sys.argv[3], sys.argv[4]
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(cert, key)
lock = threading.Lock()
count = [0]


def read_head(f):
    lines = []
    while True:
        line = f.readline()
        if not line or line in (b"\r\n", b"\n"):
            return lines
        lines.append(line.decode("latin-1").rstrip("\r\n"))


def serve(c):
    f = c.makefile("rb")
    head = read_head(f)
    if not head or not head[0].startswith("CONNECT "):
        c.close()
        return
    out = [head[0]]
    c.sendall(b"HTTP/1.1 200 Connection established\r\n\r\n")
    t = ctx.wrap_socket(c, server_side=True)
    tf = t.makefile("rb")
    req = read_head(tf)
    out.append(req[0] if req else "<no request>")
    length = 0
    for h in req[1:]:
        out.append("  header " + h)
        k, _, v = h.partition(":")
        if k.strip().lower() == "content-length":
            length = int(v.strip())
    body = tf.read(length).decode("latin-1") if length else ""
    fields = urllib.parse.parse_qsl(body, keep_blank_values=True)
    out.append("  form order: " + ",".join(k for k, _ in fields))
    out.append("  body: " + body)
    with lock:
        count[0] += 1
        token = "user-%d" % count[0]
        with open(log, "a") as fh:
            fh.write("\n".join(out) + "\n  -> %s\n" % token)
    payload = ('{"access_token":"%s","expires_in":3600,'
               '"scope":"https://www.googleapis.com/auth/cloud-platform","token_type":"Bearer"}'
               % token).encode()
    t.sendall(b"HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=UTF-8\r\n"
              b"Content-Length: %d\r\n\r\n" % len(payload) + payload)
    t.close()


s = socket.socket()
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(("127.0.0.1", port))
s.listen(16)
while True:
    conn, _ = s.accept()
    threading.Thread(target=serve, args=(conn,), daemon=True).start()
