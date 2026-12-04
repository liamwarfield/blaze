"""A stand-in OAuth 2.0 token endpoint for scripts/remote/gauth-probe (no request leaves the machine).

usage: fake-token-server.py PORT LOG EXPIRES_IN [CERT_PEM KEY_PEM]
       fake-token-server.py help

With CERT_PEM and KEY_PEM it speaks HTTPS with that certificate (an `external_account` key's
token_url and impersonation URL must be https; scripts/remote/gauth-probe makes a throwaway CA).

Answers every POST with {"access_token":"tok-<n>","expires_in":EXPIRES_IN,"token_type":"Bearer"}
(n counts the token requests from 1). Logs each request to LOG: the request line, the headers in
the order received (values of `x-goog-api-client` and `user-agent` with version numbers kept),
the form fields of the body, and for a JWT `assertion` its header and payload JSON as sent
(base64url-decoded, byte for byte), the claim names in order, `exp - iat`, and the signature
length. Times are logged as `iat`/`exp` relative to each other only.

A POST to a path ending in `:generateAccessToken` (the IAM Credentials call of an
`impersonated_service_account` key, whose URL the key file names) is logged with its JSON body as
sent and answered with {"accessToken":"imp-<n>","expireTime":"<now + EXPIRES_IN, RFC 3339 UTC>"}
(n counts these calls from 1).

A POST whose form has grant_type=urn:ietf:params:oauth:grant-type:token-exchange (the STS call of
an `external_account` key) is logged like any form and answered with
{"access_token":"sts-<n>","issued_token_type":"urn:ietf:params:oauth:token-type:access_token",
"token_type":"Bearer","expires_in":EXPIRES_IN}.

A GET (an `external_account` key's `url` credential source) is logged with its headers and
answered with the text `url-subject-token`.
"""
import ssl
import datetime
import base64
import json
import sys
import threading
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

if len(sys.argv) < 4 or sys.argv[1] in ("help", "-h", "--help"):
    print(__doc__)
    sys.exit(0)
port, log, expires_in = int(sys.argv[1]), sys.argv[2], int(sys.argv[3])
lock = threading.Lock()
count = [0]
iam_count = [0]
sts_count = [0]


def b64url_decode(s):
    return base64.urlsafe_b64decode(s + "=" * (-len(s) % 4))


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def do_POST(self):
        n = int(self.headers.get("content-length", "0"))
        body = self.rfile.read(n).decode("latin-1")
        lines = [f"{self.command} {self.path} {self.request_version}"]
        for k, v in self.headers.items():
            lines.append(f"  header {k}: {v}")
        if self.path.endswith(":generateAccessToken"):
            lines.append(f"  json body: {body}")
            expire = (datetime.datetime.now(datetime.timezone.utc)
                      + datetime.timedelta(seconds=expires_in)).strftime("%Y-%m-%dT%H:%M:%SZ")
            with lock:
                iam_count[0] += 1
                token = f"imp-{iam_count[0]}"
                with open(log, "a") as f:
                    f.write("\n".join(lines) + f"\n  -> {token}\n")
            out = json.dumps({"accessToken": token, "expireTime": expire}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json; charset=UTF-8")
            self.send_header("Content-Length", str(len(out)))
            self.end_headers()
            self.wfile.write(out)
            return
        fields = urllib.parse.parse_qsl(body, keep_blank_values=True)
        lines.append("  form order: " + ",".join(k for k, _ in fields))
        if ("grant_type", "urn:ietf:params:oauth:grant-type:token-exchange") in fields:
            lines.append("  body: " + body)
            with lock:
                sts_count[0] += 1
                token = f"sts-{sts_count[0]}"
                with open(log, "a") as f:
                    f.write("\n".join(lines) + f"\n  -> {token}\n")
            out = json.dumps({"access_token": token,
                              "issued_token_type": "urn:ietf:params:oauth:token-type:access_token",
                              "token_type": "Bearer", "expires_in": expires_in}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json; charset=UTF-8")
            self.send_header("Content-Length", str(len(out)))
            self.end_headers()
            self.wfile.write(out)
            return
        for k, v in fields:
            if k == "assertion":
                parts = v.split(".")
                header = b64url_decode(parts[0]).decode()
                payload = b64url_decode(parts[1]).decode()
                claims = json.loads(payload)
                lines.append(f"  jwt header: {header}")
                redacted = payload
                for key in ("iat", "exp"):
                    if key in claims:
                        redacted = redacted.replace(str(claims[key]), f"<{key}>", 1)
                lines.append(f"  jwt payload: {redacted}")
                lines.append(f"  jwt exp-iat: {claims.get('exp', 0) - claims.get('iat', 0)}")
                lines.append(f"  jwt signature bytes: {len(b64url_decode(parts[2]))}")
            else:
                lines.append(f"  form {k}={v}")
        with lock:
            count[0] += 1
            token = f"tok-{count[0]}"
            with open(log, "a") as f:
                f.write("\n".join(lines) + f"\n  -> {token}\n")
        out = json.dumps({"access_token": token, "expires_in": expires_in,
                          "token_type": "Bearer"}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json; charset=UTF-8")
        self.send_header("Content-Length", str(len(out)))
        self.end_headers()
        self.wfile.write(out)


    def do_GET(self):
        lines = [f"{self.command} {self.path} {self.request_version}"]
        for k, v in self.headers.items():
            lines.append(f"  header {k}: {v}")
        with lock:
            with open(log, "a") as f:
                f.write("\n".join(lines) + "\n  -> url-subject-token\n")
        out = b"url-subject-token"
        self.send_response(200)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Content-Length", str(len(out)))
        self.end_headers()
        self.wfile.write(out)


server = ThreadingHTTPServer(("127.0.0.1", port), Handler)
if len(sys.argv) >= 6:
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(sys.argv[4], sys.argv[5])
    server.socket = context.wrap_socket(server.socket, server_side=True)
server.serve_forever()
