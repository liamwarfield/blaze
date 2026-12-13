# Proxy authentication: oracle recordings

Recorded 2026-11-19 with the oracle (Bazel 9.3.2, embedded JDK Zulu 25.0.2) by
`scripts/proxy/run oracle <dir> <scenario.txt fields>`: a repository rule downloads the URL(s)
through `scripts/proxy/fake-proxy`, which answers the n-th request with the n-th response of the
list (the last repeats) and writes each request head byte for byte. Every run is a fresh server.
Tests: `tests/proxy_authentication_test.rs` (one per directory).

Each directory:

- `scenario.txt`: `<url>[,<url>] <VAR>=<proxy url, PORT = the fake proxy's port> <responses>`
  (`scripts/proxy/fake-proxy help` describes the responses).
- `NN-cC.req`: request NN (over the whole run) on connection C, as received. Only the first 45
  are kept; for scenarios Blaze stopped at with `unported!` when they were recorded (Digest MD5,
  NTLM, Negotiate) the first 3.
  The TLS ClientHello sent inside a tunnel (`NN-cC.tunnel`) is not kept.
- `events.txt`: the complete log (accept, request, response, close), so the total request
  count is there.
- `stderr.txt`: Bazel's `WARNING: Download ...` and `Error in download` lines (output base
  masked). `exit-code`: Bazel's (`query @r//:all`).

The https downloads cannot succeed (the proxy ends the tunnel after the ClientHello); what
counts is what reaches the proxy. HttpConnector retries an https failure: 8 connection objects
per run. A plain-http 407 is not retried ("GET returned 407 ...", UnrecoverableHttpException).

`https-407basic-after-direct` comes from the first version of the harness, where the registry
files were fetched directly (`NO_PROXY=bcr.bazel.build`, no repository cache) before the proxied
download: that direct fetch made the first `HttpURLConnection` before ProxyHelper cleared
`jdk.http.auth.tunneling.disabledSchemes`, so Basic stays disabled for tunnels
(`-Xlog:class+init`: `HttpURLConnection` initialised at 1.83 s, ProxyHelper's `Authenticator`
at 4.88 s). In all other directories the proxied download is the server's first HTTP
connection. With `--host_jvm_args=-Djdk.http.auth.tunneling.disabledSchemes=` the same
scenario answers Basic (not kept; Blaze has no JVM options).

## What the oracle does

| scenario | requests | credentials on the wire | result |
| --- | --- | --- | --- |
| https-200-creds | 1 per attempt | none (no challenge) | tunnel, TLS fails |
| https-407basic-ok / -close | 2, then 1 per attempt | 1st none; after the 407 `Proxy-authorization: Basic` on a new connection; later CONNECTs send it first (cache) | tunnel |
| https-407basic-wrong | 20 per attempt | 1st none, 19 Basic | `Unable to tunnel through proxy. Proxy returns "HTTP/1.1 407 Proxy Authentication Required"` |
| https-407basic-nocreds | 1 per attempt | none | same error |
| https-407basic-after-direct | 1 per attempt | none (Basic disabled) | same error |
| https-cache-evict | 2; then 20; then 20 ... | cached Basic refused: dropped from the cache, Authenticator's Basic 19 times; next attempt starts with none | same error |
| https-enc-raw / -enc-pct | 2 | `Basic` of ISO-8859-1 of the Unicode string (`é中:pé` → `6T86cOk=`; `%C3%A9%40x:p%3Aw%25` → `é@x:p:w%` → `6UB4OnA6dyU=`) | tunnel |
| https-enc-raw-utf8 | 2 | `charset="UTF-8"`: UTF-8 (`w6nkuK06cMOp`) | tunnel |
| https-port | 2 | Basic; `Host: origin.example:8443` | tunnel |
| https-407digest (MD5) | 1 per attempt | none (MD5 disabled in the JDK) | error |
| https-407digest256 | 20 per attempt | 1st none, then Digest SHA-256 with nc=00000001 and a new cnonce each time | error |
| https-407digest256-ok | 2, then 1 per attempt | Digest SHA-256 after the 407; later CONNECTs send the cached answer first: nc 2, 3, ..., a new cnonce after 5 uses | tunnel |
| https-407ntlm | NTLM handshake | NTLM type 1 | error |
| https-407negotiate | 1 per attempt | none (no Kerberos) | error |
| https-407multi (Negotiate, NTLM, Digest MD5, Basic) | 1 per attempt | none: Digest is chosen and cannot answer; no fall back | error |
| https-407digestmd5-basic | 1 per attempt | none: no fall back to Basic | error |
| https-407basic-dup (Basic, then Basic `charset="UTF-8"`) | 2, then 1 per attempt | the later challenge: UTF-8 (`w6nkuK06cMOp`) | tunnel |
| https-407basic-dup-rev (the same, UTF-8 first) | 2, then 1 per attempt | the later challenge: ISO-8859-1 (`6T86cOk=`) | tunnel |
| https-407digest-dup (Digest SHA-256, then Digest MD5) | 1 per attempt | none: the later challenge (MD5) is chosen | error |
| https-407digest-dup-rev (the same, MD5 first) | 20 per attempt | the later challenge: Digest SHA-256, as https-407digest256 | error |
| https-407ntlm-basic | NTLM | NTLM, not Basic | tunnel |
| https-407ntlm-nocreds / -digest256-nocreds | 1 per attempt | none | error |
| http-200-creds | 1 | Bazel's own `Proxy-Authorization` (HttpConnector, the internal bytes) | 200 |
| http-200-nocreds | 1 | none | 200 |
| http-407basic-ok | 2 | Bazel's header; after the 407 the JDK's Basic replaces its value in place, new connection | 200 |
| http-407basic-wrong | 20 | as above | `GET returned 407 Proxy Authentication Required` |
| http-407basic-nocreds | 1 | none | same |
| http-407digest (MD5) / http-407multi | 1 | Bazel's Basic only | same |
| http-407digest256 | 2 | Digest SHA-256 replaces Bazel's | 200 |
| http-407digest256-twice | 3 | the second download sends the cached Digest first: its own `uri`, nc=00000002, the same cnonce | 200, 200 |
| http-407ntlm | 39 | NTLM | 407 |
| http-enc-raw / -enc-pct | 1 | Bazel's: UTF-8 bytes (`w6nkuK06cMOp`, `w6lAeDpwOncl`) | 200 |
| http-enc-raw-407 | 2 | Bazel's `w6nkuK06cMOp`, then the JDK's `6T86cOk=` | 200 |
| http-enc-raw-407-twice | 3 | the second download starts with the cached `6T86cOk=` (and reuses the keep-alive connection) | 200, 200 |
| http-enc-raw-utf8 | 2 | Bazel's, then UTF-8 | 200 |
| http-cache-evict | 2 + 20 | second download: cached value refused, 19 more | 407 |

## Re-recorded and added 2026-12-13 (remote-9)

Recorded with the harness of that day, whose repository rule names its outputs `f0`, `f1`, ...
(so `stderr.txt` says `.../+dl+r/f0`): `https-407digest256` (re-recorded: its first 45 requests
replace the first 3), `https-407digest256-ok` and `http-407digest256-twice` (new). The cnonce of
a Digest answer is random; the tests check each answer's `response` against its own cnonce and
compare which requests share a cnonce (`normalize_digest` in the test).

Added the same day: `https-407basic-dup`, `-dup-rev`, `https-407digest-dup` and `-dup-rev` (two
challenges of one scheme in one 407; the JDK answers the later one). `https-407digest-dup-rev`
keeps its first 45 of 160 requests.

Added the same day with two proxy variables and a mirror list (`scripts/proxy/run` takes several
`<VAR>=<url>` and `a|b` mirrors since then): `mirror-407basic-cached`,
`mirror-407basic-authenticator` and `mirror-407basic-cached-refused`. Each downloads
`https://origin.example/f|http://origin.example/g` with `HTTPS_PROXY=http://user:pass@...` and
`HTTP_PROXY=http://...` on the same fake proxy: 8 attempts at the https URL fail at TLS, then
the http mirror is fetched. The http request carries no caller `Proxy-Authorization`, so the
JDK's own `Proxy-authorization` is added to the request head:

| scenario | http requests | where the JDK's `Proxy-authorization` goes | result |
|---|---|---|---|
| mirror-407basic-cached (407 to the first CONNECT) | 1 | cached from the tunnel: right after the caller's headers, before `Host` | 200 |
| mirror-407basic-authenticator (no 407 to a CONNECT) | 2 | 1st none; after the 407, the `Authenticator`'s Basic last, after `Proxy-Connection` | 200 |
| mirror-407basic-cached-refused (and a 407 to the first GET) | 2 | the cached one after the caller's headers; after the 407 the new one in the same place | 200 |
