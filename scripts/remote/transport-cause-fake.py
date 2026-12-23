#!/usr/bin/env python3
"""Fake servers on 127.0.0.1 that fail a gRPC call in the transport, for the oracle's
--remote_grpc_log (scripts/remote/transport-cause-probe).

usage: transport-cause-fake.py MODE PORT LOG [CERT KEY CLIENT_CA]
       transport-cause-fake.py help

MODE
  tcp-reset   speaks HTTP/2 (SETTINGS, SETTINGS ack); when a call's HEADERS frame arrives it
              closes the socket with SO_LINGER 0, so the client sees a TCP reset mid-call.
  rst-stream  speaks HTTP/2; answers every call's HEADERS frame with RST_STREAM
              (INTERNAL_ERROR) on that stream and keeps the connection.
  bad-frame   speaks HTTP/2; after a call's HEADERS frame it sends a DATA frame on stream 0,
              which the client must treat as a connection error (PROTOCOL_ERROR).
  tls-alert   a TLS server (ALPN h2) with CERT and KEY that requires a client certificate
              signed by CLIENT_CA; a client without one gets a fatal alert in the handshake.

Every connection and frame is appended to LOG. The server listens on 127.0.0.1 only and runs
until it is killed.
"""
import socket
import ssl
import struct
import sys
import threading

PREFACE = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n"


def frame(ftype, flags, stream, payload=b""):
    return struct.pack(">I", len(payload))[1:] + bytes([ftype, flags]) + struct.pack(">I", stream) + payload


def read_exact(sock, n):
    data = b""
    while len(data) < n:
        chunk = sock.recv(n - len(data))
        if not chunk:
            raise EOFError
        data += chunk
    return data


def log_line(log, lock, text):
    with lock:
        with open(log, "a") as f:
            f.write(text + "\n")


def serve_h2(conn, mode, log, lock, peer):
    try:
        if read_exact(conn, len(PREFACE)) != PREFACE:
            log_line(log, lock, f"{peer} no preface")
            return
        conn.sendall(frame(4, 0, 0))  # SETTINGS (empty)
        while True:
            head = read_exact(conn, 9)
            length = int.from_bytes(head[:3], "big")
            ftype, flags = head[3], head[4]
            stream = int.from_bytes(head[5:9], "big") & 0x7FFFFFFF
            payload = read_exact(conn, length)
            log_line(log, lock, f"{peer} frame type={ftype} flags={flags} stream={stream} len={length}")
            if ftype == 4 and not flags & 1:
                conn.sendall(frame(4, 1, 0))  # SETTINGS ack
            elif ftype == 6 and not flags & 1:
                conn.sendall(frame(6, 1, 0, payload))  # PING ack
            elif ftype == 1:  # HEADERS: a call
                if mode == "tcp-reset":
                    conn.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
                    log_line(log, lock, f"{peer} reset")
                    conn.close()
                    return
                if mode == "rst-stream":
                    conn.sendall(frame(3, 0, stream, struct.pack(">I", 2)))
                    log_line(log, lock, f"{peer} rst_stream {stream}")
                elif mode == "bad-frame":
                    conn.sendall(frame(0, 0, 0, b"x"))
                    log_line(log, lock, f"{peer} data on stream 0")
    except (EOFError, OSError) as e:
        log_line(log, lock, f"{peer} closed: {e!r}")
    finally:
        try:
            conn.close()
        except OSError:
            pass


def serve_tls(conn, context, log, lock, peer):
    try:
        tls = context.wrap_socket(conn, server_side=True)
        log_line(log, lock, f"{peer} handshake done (unexpected)")
        tls.close()
    except (ssl.SSLError, OSError) as e:
        log_line(log, lock, f"{peer} handshake failed: {e!r}")
        try:
            conn.close()
        except OSError:
            pass


def main(argv):
    if len(argv) >= 2 and argv[1] == "help":
        print(__doc__)
        return 0
    if len(argv) < 4 or argv[1] not in ("tcp-reset", "rst-stream", "bad-frame", "tls-alert"):
        print(__doc__)
        return 2
    mode, port, log = argv[1], int(argv[2]), argv[3]
    context = None
    if mode == "tls-alert":
        if len(argv) != 7:
            print(__doc__)
            return 2
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(argv[4], argv[5])
        context.load_verify_locations(argv[6])
        context.verify_mode = ssl.CERT_REQUIRED
        context.set_alpn_protocols(["h2"])
    lock = threading.Lock()
    server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    server.bind(("127.0.0.1", port))
    server.listen(16)
    log_line(log, lock, f"listening 127.0.0.1:{port} mode={mode}")
    while True:
        conn, addr = server.accept()
        peer = f"{addr[0]}:{addr[1]}"
        log_line(log, lock, f"{peer} connected")
        if context is not None:
            target, args = serve_tls, (conn, context, log, lock, peer)
        else:
            target, args = serve_h2, (conn, mode, log, lock, peer)
        threading.Thread(target=target, args=args, daemon=True).start()


if __name__ == "__main__":
    sys.exit(main(sys.argv))
