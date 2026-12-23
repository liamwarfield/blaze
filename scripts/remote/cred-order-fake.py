#!/usr/bin/env python3
"""Local fakes for scripts/remote/cred-order-probe (nothing leaves the machine; 127.0.0.1 only).

usage: cred-order-fake.py token PORT LOG MODE
       cred-order-fake.py reapi PORT LOG
       cred-order-fake.py help

token  An OAuth 2.0 token endpoint on http://127.0.0.1:PORT. MODE `ok` answers every POST with
       {"access_token":"tok-<n>","expires_in":3600,"token_type":"Bearer"}; MODE `500` answers
       every POST with HTTP 500 and the body {"error":"probe_failure"}; MODE `400` answers every
       POST with HTTP 400 and the body {"error":"invalid_grant"}. Each request's line is
       appended to LOG with the answer's status.
reapi  A gRPC server on 127.0.0.1:PORT (plaintext). For every call it appends to LOG the method
       and the call's metadata in the order the gRPC library hands it over (`key=value`, binary
       values as their length). Capabilities.GetCapabilities is answered with the capabilities
       of a cache (SHA256, action cache updates, absolute symlinks allowed, API 2.0); every
       other method with UNIMPLEMENTED.
"""
import http.server
import json
import sys
import threading
from concurrent import futures


def varint(n):
    out = bytearray()
    while True:
        b = n & 0x7F
        n >>= 7
        if n:
            out.append(b | 0x80)
        else:
            out.append(b)
            return bytes(out)


def field(num, wire, payload):
    key = varint((num << 3) | wire)
    if wire == 0:
        return key + varint(payload)
    return key + varint(len(payload)) + payload


def server_capabilities():
    # CacheCapabilities: digest_functions=[SHA256(1)], action_cache_update_capabilities
    # {update_enabled: true}, max_batch_total_size_bytes=4 MiB, symlink_absolute_path_strategy
    # ALLOWED(2).
    cache = (
        field(1, 0, 1)
        + field(2, 2, field(1, 0, 1))
        + field(4, 0, 4 * 1024 * 1024)
        + field(5, 0, 2)
    )
    semver_2_0 = field(1, 0, 2)
    # ServerCapabilities: cache_capabilities (1), low_api_version (4), high_api_version (5).
    return field(1, 2, cache) + field(4, 2, semver_2_0) + field(5, 2, semver_2_0)


def run_token(port, log, mode):
    lock = threading.Lock()
    count = [0]

    class Handler(http.server.BaseHTTPRequestHandler):
        def do_POST(self):
            length = int(self.headers.get("Content-Length", "0"))
            self.rfile.read(length)
            with lock:
                count[0] += 1
                n = count[0]
            if mode == "500":
                status, body = 500, b'{"error":"probe_failure"}'
            elif mode == "400":
                status, body = 400, b'{"error":"invalid_grant"}'
            else:
                status = 200
                body = json.dumps(
                    {"access_token": f"tok-{n}", "expires_in": 3600, "token_type": "Bearer"}
                ).encode()
            with open(log, "a") as f:
                f.write(f"{self.requestline} -> {status}\n")
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *args):
            pass

    http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()


def run_reapi(port, log):
    import grpc

    caps = server_capabilities()
    lock = threading.Lock()

    def record(method, metadata):
        parts = []
        for key, value in metadata:
            if isinstance(value, bytes):
                parts.append(f"{key}=<{len(value)} bytes>")
            else:
                parts.append(f"{key}={value}")
        with lock, open(log, "a") as f:
            f.write(f"{method} | {' | '.join(parts)}\n")

    class Handler(grpc.GenericRpcHandler):
        def service(self, details):
            method = details.method
            record(method, details.invocation_metadata)
            if method == "/build.bazel.remote.execution.v2.Capabilities/GetCapabilities":
                return grpc.unary_unary_rpc_method_handler(lambda req, ctx: caps)
            # No handler: the library answers UNIMPLEMENTED (streaming methods included).
            return None

    server = grpc.server(futures.ThreadPoolExecutor(max_workers=8), handlers=[Handler()])
    server.add_insecure_port(f"127.0.0.1:{port}")
    server.start()
    server.wait_for_termination()


def main():
    args = sys.argv[1:]
    if not args or args[0] == "help":
        print(__doc__)
        return 0 if args else 2
    if args[0] == "token" and len(args) == 4 and args[3] in ("ok", "500", "400"):
        run_token(int(args[1]), args[2], args[3])
    elif args[0] == "reapi" and len(args) == 3:
        run_reapi(int(args[1]), args[2])
    else:
        print(__doc__)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
