"""Rewrites every `Bearer <JWT>` in a log as its decoded header and payload, for comparing the
self-signed JWTs of the oracle and Blaze (scripts/remote/gauth-probe).

usage: decode-jwt.py < LOG
       decode-jwt.py help

A JWT (three base64url parts) becomes
  Bearer jwt{header=<JSON as sent> payload=<JSON as sent, iat/exp as <iat>/<exp>> exp-iat=<s> sig=<n> bytes #<k>}
where k numbers the distinct JWTs of the input from 1, so a reused JWT shows the same number.
Other text passes unchanged.
"""
import base64
import json
import re
import sys

if len(sys.argv) > 1:
    print(__doc__)
    sys.exit(0 if sys.argv[1] in ("help", "-h", "--help") else 2)

seen = {}


def b64url_decode(s):
    return base64.urlsafe_b64decode(s + "=" * (-len(s) % 4))


def decode(match):
    token = match.group(1)
    parts = token.split(".")
    try:
        header = b64url_decode(parts[0]).decode()
        payload = b64url_decode(parts[1]).decode()
        claims = json.loads(payload)
        signature = len(b64url_decode(parts[2]))
    except Exception:  # not a JWT: leave it
        return match.group(0)
    number = seen.setdefault(token, len(seen) + 1)
    redacted = payload
    for key in ("iat", "exp"):
        if key in claims:
            redacted = redacted.replace('"%s":%s' % (key, claims[key]), '"%s":<%s>' % (key, key), 1)
    return "Bearer jwt{header=%s payload=%s exp-iat=%s sig=%d bytes #%d}" % (
        header, redacted, claims.get("exp", 0) - claims.get("iat", 0), signature, number)


pattern = re.compile(r"Bearer (eyJ[A-Za-z0-9_-]*\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+)")
for line in sys.stdin:
    sys.stdout.write(pattern.sub(decode, line))
