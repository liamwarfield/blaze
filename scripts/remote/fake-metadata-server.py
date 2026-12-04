"""Stand-ins for the GCE metadata server and Cloud Shell's credential port, for
scripts/remote/gauth-probe (127.0.0.1 only; nothing leaves the machine).

usage: fake-metadata-server.py metadata PORT LOG
       fake-metadata-server.py cloudshell PORT LOG
       fake-metadata-server.py aws PORT LOG
       fake-metadata-server.py help

metadata: an HTTP server that answers every request with the header `Metadata-Flavor: Google`:
  /computeMetadata/v1/instance/service-accounts/default/token  -> {"access_token":"gce-<n>",
      "expires_in":3600,"token_type":"Bearer"} (n counts these requests from 1)
  /computeMetadata/v1/universe/universe_domain                  -> googleapis.com
  anything else                                                  -> 200, empty body
  Each request is logged: request line and headers in the order received.
aws: an HTTP server standing in for the EC2 instance metadata service:
  PUT /latest/api/token                                 -> imds-session-token
  GET /latest/meta-data/placement/availability-zone     -> us-east-1b
  GET /latest/meta-data/iam/security-credentials        -> probe-role
  GET /latest/meta-data/iam/security-credentials/probe-role -> {"AccessKeyId":"AKIDIMDSPROBE",
      "SecretAccessKey":"imds-probe-secret","Token":"imds-probe-session"}
  Each request is logged: request line and headers in the order received.
cloudshell: a TCP server that logs what a client writes (repr) and answers with the line
  `47\n` followed by `["probe@example.com","probe-project","cs-<n>",3600]`, then closes.
"""
import socket
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

if len(sys.argv) < 4 or sys.argv[1] in ("help", "-h", "--help"):
    print(__doc__)
    sys.exit(0)
mode, port, log = sys.argv[1], int(sys.argv[2]), sys.argv[3]
lock = threading.Lock()
count = [0]


def note(text):
    with lock:
        with open(log, "a") as f:
            f.write(text + "\n")


class Metadata(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def do_GET(self):
        lines = [f"{self.command} {self.path} {self.request_version}"]
        lines += [f"  header {k}: {v}" for k, v in self.headers.items()]
        path = self.path.split("?")[0]
        if path == "/computeMetadata/v1/instance/service-accounts/default/token":
            with lock:
                count[0] += 1
                n = count[0]
            body = ('{"access_token":"gce-%d","expires_in":3600,"token_type":"Bearer"}' % n).encode()
            lines.append(f"  -> gce-{n}")
        elif path == "/computeMetadata/v1/universe/universe_domain":
            body = b"googleapis.com"
        else:
            body = b""
        note("\n".join(lines))
        self.send_response(200)
        self.send_header("Metadata-Flavor", "Google")
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


class Aws(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def answer(self):
        lines = [f"{self.command} {self.path} {self.request_version}"]
        lines += [f"  header {k}: {v}" for k, v in self.headers.items()]
        n = int(self.headers.get("content-length", "0") or "0")
        if n:
            self.rfile.read(n)
        bodies = {
            ("PUT", "/latest/api/token"): b"imds-session-token",
            ("GET", "/latest/meta-data/placement/availability-zone"): b"us-east-1b",
            ("GET", "/latest/meta-data/iam/security-credentials"): b"probe-role",
            ("GET", "/latest/meta-data/iam/security-credentials/probe-role"):
                b'{"AccessKeyId":"AKIDIMDSPROBE","SecretAccessKey":"imds-probe-secret",'
                b'"Token":"imds-probe-session"}',
        }
        body = bodies.get((self.command, self.path))
        note("\n".join(lines))
        self.send_response(200 if body is not None else 404)
        body = body or b""
        self.send_header("Content-Type", "text/plain")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    do_GET = answer
    do_PUT = answer


def cloudshell():
    s = socket.socket()
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(("127.0.0.1", port))
    s.listen(16)
    while True:
        c, _ = s.accept()
        c.settimeout(2)
        data = b""
        try:
            while not data.endswith(b"\n[]\n") and len(data) < 1024:
                piece = c.recv(1024)
                if not piece:
                    break
                data += piece
        except socket.timeout:
            pass
        with lock:
            count[0] += 1
            n = count[0]
        note(f"cloudshell request {data!r} -> cs-{n}")
        payload = '["probe@example.com","probe-project","cs-%d",3600]' % n
        c.sendall(b"%d\n%s" % (len(payload), payload.encode()))
        c.close()


if mode == "metadata":
    ThreadingHTTPServer(("127.0.0.1", port), Metadata).serve_forever()
elif mode == "aws":
    ThreadingHTTPServer(("127.0.0.1", port), Aws).serve_forever()
elif mode == "cloudshell":
    cloudshell()
else:
    print(__doc__)
    sys.exit(2)
