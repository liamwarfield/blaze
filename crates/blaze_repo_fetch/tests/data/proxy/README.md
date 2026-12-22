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
  Negotiate) the first 3. The NTLM scenarios were recorded again when NTLM was ported (see the
  last section).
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

## SOCKS proxies, added 2026-12-13 (remote-9)

Recorded with `scripts/proxy/run oracle <dir> <url> <VAR>=socks…://127.0.0.1:PORT socks:<spec>
--host_jvm_args=-Duser.name=socksuser --max_idle_secs=60`: the proxy is
`scripts/proxy/fake-socks`, which answers from its spec alone (it never connects anywhere) and
logs every byte the client sends before the tunnel (`cC.socks`, the first 3 kept), the HTTP
heads sent through the tunnel (`NN-cC.req`) and the events (`events.txt`, with an `accept` line
per connection). `startup-options.txt` holds the extra startup options of the recording; the
test sets the same system properties. The targets are `http://localhost/f` and
`https://localhost/f`: the JDK resolves the target itself (`new InetSocketAddress`) and sends the
address (ATYP 01, 127.0.0.1), so no name leaves the machine. For a name that does not resolve
see the next section.

**The JDK sends the login name to a SOCKS server.** With username/password chosen by the server,
`SocksSocketImpl` asks the default `Authenticator` as a server request; ProxyHelper's answers
proxy requests only, so the JDK sends the system property `user.name` (the account's login name
unless `-Duser.name` is given) with an empty password, whether or not the proxy URL has
credentials. SOCKS4 sends `user.name` as its USERID. The recordings mask it with
`-Duser.name=socksuser`. The proxy URL's credentials are not used for SOCKS; for an http URL
Bazel's `Proxy-Authorization: Basic …` goes to the origin, inside the tunnel.

`socks://`, `socks4://` and `socks5://` are all `Proxy.Type.SOCKS` in ProxyHelper, so all three
speak SOCKS5 (greeting with methods 00 and 02); SOCKS4 only with `-DsocksProxyVersion=4`
(`http-socks4-v4`). A SOCKS failure on an http URL is a `SocketException`, which HttpConnector
retries: 8 connection objects per download attempt, 6 attempts, 48 connections. On https the
tunnel is granted and TLS fails (8 connections, the download is not retried).

| scenario | proxy URL, spec | connections | on the wire | result |
|---|---|---|---|---|
| http-socks5-noauth | socks5://, v5noauth | 1 | 05 02 00 02; CONNECT 127.0.0.1:80 | 200 |
| http-socks-noauth | socks://, v5noauth | 1 | the same | 200 |
| http-socks4-noauth | socks4://, v5noauth | 1 | the same (SOCKS5) | 200 |
| http-socks5-userpass | socks5://user:pass@, v5userpass | 1 | RFC 1929 `socksuser` / empty password; `Proxy-Authorization: Basic dXNlcjpwYXNz` to the origin | 200 |
| http-socks5-userpass-nocreds | socks5://, v5userpass | 1 | `socksuser` / empty password | 200 |
| http-socks5-userpass-fail | socks5://user:pass@, v5userpass-fail | 48 | `socksuser` / empty password, refused | `SOCKS : authentication failed` |
| http-socks5-none | socks5://, v5none | 48 | method FF | `SOCKS : No acceptable methods` |
| http-socks5-refused | socks5://, v5refused | 48 | CONNECT answered with REP 05 | `SOCKS: Connection refused` |
| https-socks5-noauth | socks5://, v5noauth | 8 | CONNECT 127.0.0.1:443, then the ClientHello | `Remote host terminated the handshake` |
| http-socks4-v4 | socks4://, v4ok, `-DsocksProxyVersion=4` | 1 | SOCKS4 CONNECT 127.0.0.1:80, USERID `socksuser` | 200 |

The six successful scenarios have an empty `stderr.txt`.

## SOCKS to a name that does not resolve, added 2026-12-13 (remote-9)

Recorded with `PROXY_RUN_PRIVATE_NET=1 PROXY_RUN_HOSTNAME=blazehost scripts/proxy/run oracle
<dir> http://origin.invalid/f HTTP_PROXY=socks5://127.0.0.1:PORT socks:<spec>
--max_idle_secs=60`. The oracle and the fake SOCKS server run together in a network namespace of
their own whose only interface is loopback, with the resolver's sockets hidden
(`scripts/proxy/run help`; `scripts/proxy/run netcheck origin.invalid` shows that the lookup
fails inside it). The name is under `.invalid` (RFC 2606), so it resolves nowhere. The JDK's
lookup of it fails, the endpoint stays unresolved, and no user name is asked for (no
`startup-options.txt`). The test marks `.invalid` hosts as unknown to Blaze's resolver, so it
makes no lookup.

| scenario | spec | connections | on the wire | result |
|---|---|---|---|---|
| http-socks5-domain | v5noauth | 1 | 05 02 00 02; CONNECT ATYP 03 `0e` `origin.invalid` port 80 | 200 |
| http-socks5-v4reject-domain | v4reject | 1 | 05 02 00 02, answered with the SOCKS4 reply `00 5b` + 6 zero bytes | `Unknown host: ` (UnrecoverableHttpException, not retried) |

In the second, the answer is not a SOCKS5 one, so the JDK would fall back to SOCKS4, which cannot
carry a name. It throws an `UnknownHostException` before sending anything more. The exception's
message is empty because the embedded JDK's `java.security` sets
`jdk.includeInExceptions=hostInfoExclSocket`, which leaves host details out of socket
exceptions. A server that just closes the connection after the greeting gives `Malformed reply
from SOCKS server` instead (a `SocketException`, retried: 48 connections; not kept).

## NTLM, added 2026-12-13 (remote-9)

Recorded with `PROXY_RUN_HOSTNAME=blazehost scripts/proxy/run oracle <dir> <url>
<VAR>=http://user:pass@127.0.0.1:PORT <responses> --max_idle_secs=60`. The JDK puts the
machine's host name (`InetAddress.getLocalHost().getHostName()`) into every type 3 message, so
with `PROXY_RUN_HOSTNAME` the proxied Bazel runs in a UTS namespace of its own whose host name is
that value (`unshare`; the process keeps the user's uid and stays in the agents' slice). Both
sides of a comparison use it: `run-environment.txt` holds the value, and the test gives Blaze the
same host name. The credentials are the fake ones (`user` / `pass`, `blaze\user`).

The fake proxy's `ntlm2` and `ntlm2oem` responses are fixed CHALLENGE_MESSAGEs (MS-NLMP
§2.2.1.2), server challenge `0123456789abcdef`, target `BLAZE`: Unicode with target
information (flags 0x00818205), and OEM without (0x00000206).

What the JDK does (`ntlm.version` unset, so LMv2 and NTLMv2):

- A bare `NTLM` challenge is answered on a new connection with a NEGOTIATE_MESSAGE (type 1,
  flags 0x00088207, the same 32 bytes every time).
- The proxy's type 2 is answered on the same connection with an AUTHENTICATE_MESSAGE (type 3):
  flags 0x88200 plus the Unicode/OEM bits of the type 2, the domain, user and host fields, the
  LMv2 response (24 bytes), the NTLMv2 response (a 16-byte proof, then a blob with the time,
  the client challenge and the type 2's target information) and an empty session key.
- A bare challenge after a type 1 is answered with a type 1 again on that connection; one after
  a type 3 starts over on a new connection, which counts toward the limit of 20.
- NTLM is never sent before the proxy asks, also after a success.

| scenario | requests (connections) | on the wire | result |
|---|---|---|---|
| http-407ntlm (`407:ntlm`) | 39 (20) | Bazel's Basic; then per connection the type 1 twice, in place of Bazel's value | 407 |
| https-407ntlm | 39 (20) per attempt, 312 in all | none; then per connection the type 1 twice | tunnel error |
| http-407ntlm2-ok | 3 (2) | Bazel's Basic; type 1 on c2; type 3 on c2 | 200 |
| https-407ntlm2-ok | 3 (2), then 1 per attempt | none; type 1; type 3 on the same connection; later CONNECTs carry nothing | tunnel, TLS fails |
| http-407ntlm2oem-ok | 3 (2) | the type 3 with OEM strings and a blob without target information | 200 |
| http-407ntlm2-domain (`blaze%5Cuser`) | 3 (2) | domain `BLAZE`, user `user` | 200 |
| http-407ntlm2-refused | 39 (20) | type 1, type 3 refused with a bare challenge, a new connection, type 1, ... | 407 |
| https-407ntlm2-refused | 39 (20) per attempt, 312 in all | the same | tunnel error |
| https-407ntlm-basic (`407:ntlm+basic,ok`) | 2, then 1 per attempt | the type 1, not Basic; the proxy lets the tunnel through | tunnel, TLS fails |

`http-407ntlm`, `https-407ntlm` and `https-407ntlm-basic` were recorded again under the fixed
host name; their first requests are byte for byte those of the earlier recordings, and the first
45 are kept now. The client challenge and the time differ per run: the test checks every type 3
message (Blaze's and the oracle's) against its own client challenge and time, then sets those
bytes to zero (`normalize_ntlm` in the test names them with their MS-NLMP sections). In these
scenarios the test also compares the connection each request goes on.

`http-407ntlm2-ok`, `http-407ntlm2oem-ok` and `http-407ntlm2-domain` have an empty
`stderr.txt`.

### Privacy check

Before a recording is placed in this directory, run `scripts/proxy/check-private <dir>...` on
it. It reads every file, and every base64 token after `NTLM ` or `Basic ` decoded, as Latin-1
and as UTF-16LE (at both byte alignments, which covers the Unicode and the OEM strings of an
NTLM message), and looks, ignoring case, for the machine's host name (whole and its first
label), the login name and the home directory path. It prints only the kind of a finding, never
the value, and exits 1 when it finds one. Run on the new and re-recorded directories before they
were placed here (2026-12-13): clean.

## Unchecked exceptions while a challenge is answered, added 2026-12-13 (remote-9)

Recorded with `PROXY_RUN_HOSTNAME=blazehost scripts/proxy/run oracle <dir> <url>
<VAR>=http://user:pass@127.0.0.1:PORT <responses> --max_idle_secs=60`. These use the fake
proxy's schemes `ntlmbad` (`NTLM %%%%`, not base64), `digestnononce` (a Digest challenge
without a nonce), `ntlm2big` (`ntlm2` with its target information at offset 0x7ffffffc) and the
empty list `407:` (a 407 without `Proxy-Authenticate`). For a crash, `stderr.txt` keeps the
`FATAL:` line, the exception under it and every `Caused by:` line, without the stack frames;
otherwise the `WARNING: Download` and `Error in download` lines.

| scenario | responses | requests (connections) | result |
|---|---|---|---|
| http-407ntlm-bad | `407:ntlm,407:ntlmbad` | 2 (2) | crash, exit 37: `RuntimeException: java.lang.IllegalArgumentException: Illegal base64 character 25` |
| https-407ntlm-bad | the same | 2 (2) | `UnrecoverableHttpException Illegal base64 character 25`, exit 7 |
| http-407ntlm-noheader | `407:ntlm,407:` | 2 (2) | crash: `RuntimeException: java.lang.NullPointerException: Cannot invoke "String.length()" ...` |
| https-407ntlm-noheader | the same | 2 (2) | crash: the NullPointerException itself |
| mirror-407digest-cached-nononce | two URLs, `407:digest256,ok,407:digestnononce` | 3 (2) | the first download 200; the second crashes: `RuntimeException: java.lang.NullPointerException: Cannot invoke "String.equals(Object)" ...` |
| mirror-https-407digest-cached-nononce | the same, https | 3 (3) | the first tunnel granted, TLS fails; its retry crashes with the NullPointerException itself |
| http-407ntlm2big | `407:ntlm,407:ntlm2big` | 3 (3) | `GET returned 407`, exit 7 |

Through the proxy, the exception is thrown while `getInputStream` answers the 407. HttpConnector
calls `getResponseCode` first, which asks `getInputStream` again and gets the exception it kept,
wrapped in a new `RuntimeException`. Nothing catches that: Starlark wraps it
(`UncheckedEvalException`), Skyframe reports an unrecoverable error, and the server crashes.

In a tunnel, the 407 is answered inside `connect()`, which HttpConnector calls before
`getResponseCode`, and the exception comes out unwrapped. HttpConnector turns an
IllegalArgumentException into an UnrecoverableHttpException with its message; a
NullPointerException goes on and crashes the server.

The NullPointerException messages are the JVM's own text and are taken from these recordings.

`http-407ntlm2big` ends in no exception. The end of the target information passes 2^31, but
`Arrays.copyOfRange` subtracts the start from that end in the same 32-bit arithmetic, which
gives the length back. The copy then starts past the end of the message, which `NTLM.Reader`
reports as its NTLMException. No type 3 is sent, the first attempt fails with "Authentication
failure" and is retried, and the retry's type 2 gets no answer.

## Added 2026-12-22 (remote-9): Digest with the other algorithms of the JDK's provider

`407:digest-<ALG>,ok` (scripts/proxy/fake-proxy: digest256 with `algorithm=<ALG>`), proxy URL
`http://user:pass@127.0.0.1:PORT`, one download of `http://origin.example/f`. MD5 and SHA-1 are the
only disabled digests, so the JDK answers each of these with that algorithm.

| scenario | algorithm | requests (connections) | Proxy-Authorization | result |
|---|---|---|---|---|
| http-407digest-sha3-256 | SHA3-256 | 2 (2) | Bazel's Basic; then Digest SHA3-256 | 200 |
| http-407digest-sha3-512 | SHA3-512 | 2 (2) | Bazel's Basic; then Digest SHA3-512 | 200 |
| http-407digest-shake128 | SHAKE128-256 | 2 (2) | Bazel's Basic; then Digest SHAKE128-256 (32 bytes) | 200 |
| http-407digest-shake256 | SHAKE256-512 | 2 (2) | Bazel's Basic; then Digest SHAKE256-512 (64 bytes) | 200 |
| http-407digest-md2 | MD2 | 2 (2) | Bazel's Basic; then Digest MD2 | 200 |

Their `stderr.txt` is empty (no WARNING or Error line).

## Added 2026-12-22 (remote-9): Digest with charset=UTF-8 (NFC)

`407:digestutf8,ok` (scripts/proxy/fake-proxy: digest256 with `charset=UTF-8`). The user name
in the proxy URL is percent-encoded UTF-8 and is not in NFC; with charset=UTF-8 the JDK hashes
the NFC form of `user:realm:` (DigestAuthentication.encode), and writes the header's
`username` as it is, in ISO-8859-1 (`?` for each combining mark).

| scenario | user (proxy URL) | NFC hashed | `username` | requests (connections) | result |
|---|---|---|---|---|---|
| http-407digestutf8-decomposed | `e%CC%81user` | `éuser` | `e?user` | 2 (2) | 200 |
| http-407digestutf8-reorder | `a%CC%81%CC%A3user` | `ạ́user` | `a??user` | 2 (2) | 200 |

Their `stderr.txt` is empty. Blaze's NFC is of Unicode 18.0 and the JDK's of 16.0; the two
recordings hold no character where they differ (docs/not-ported.md).

## Added 2026-12-22 (remote-9): host names that are not UTF-8 or not ASCII

`407:ntlm,407:ntlm2,ok` as `http-407ntlm2-ok`, recorded with `PROXY_RUN_PRIVATE_NET=1` and
`PROXY_RUN_HOSTNAME_HEX` (the machine's host name as bytes, set in the namespace; in
`run-environment.txt`). Only nss-myhostname can find a name there, and it finds the machine's
name only. The test takes the expected workstation name from the oracle's type 3.

| scenario | host name bytes | type 3 workstation | requests (connections) | result |
|---|---|---|---|---|
| http-407ntlm2-host-latin1 | `68 e9 73 74` | `hést` | 3 (2) | 200 |
| http-407ntlm2-host-utf8 | `68 c3 a9 73 74` | `localhost` | 3 (2) | 200 |
| http-407ntlm2-host-euro | `68 e2 82 ac 73 74` | `localhost` | 3 (2) | 200 |
| http-407ntlm2-host-surrogate | `68 ed a0 80 73 74` | `localhost` | 3 (2) | 200 |
| http-407ntlm2-host-nul | `68 c0 80 73 74` | `localhost` | 3 (2) | 200 |

Their `stderr.txt` is empty.

### Follow-up of 2026-12-22: invalid byte patterns, and hosts entries

The same scenario; some recordings add `PROXY_RUN_HOSTS_NAME_HEX` (a hosts file in the
namespace naming these bytes, so a decoded name that is not the machine's can be found and seen
in the type 3).

| scenario | host name bytes | hosts entries | type 3 workstation |
|---|---|---|---|
| http-407ntlm2-host-cut | `68 73 74 e2` | none | `hstâ` |
| http-407ntlm2-host-utf8-hosts | `68 c3 a9 73 74` | `68 e9 73 74` | `hést` |
| http-407ntlm2-host-cont | `68 80 73 74` | none | `localhost` |
| http-407ntlm2-host-cont-hosts | `68 80 73 74` | `h?st`, `hst`, `h??st` | `localhost` |
| http-407ntlm2-host-cont-trunc | `68 80 73 74` | `68 80 73` | `h\u0080s` |
| http-407ntlm2-host-four | `68 f0 9f 98 80 73 74` | none | `localhost` |
| http-407ntlm2-host-four-hosts | `68 f0 9f 98 80 73 74` | `h?st` to `h????st`, `hst`, `68 f0 3f 3f 3f 73 74`, `68 f0 73 74` | `localhost` |
| http-407ntlm2-host-four-trunc | `68 f0 9f 98 80 73 74` | `68 f0 9f 98` | `hð\u009f\u0098` |

The JVM makes a String of one unit per byte that is not a continuation byte and reads the units
from the start, so a continuation byte read as its own unit pushes the last bytes out
(`-cont-trunc`, `-four-trunc`). All requests: 3 (2 connections), 200. `stderr.txt` empty.
