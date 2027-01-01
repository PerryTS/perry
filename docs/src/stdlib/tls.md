# TLS and certificates

This page is for programs that set certificates or algorithms themselves, with `node:tls`,
`node:https` or `node:http2`. An ordinary `fetch("https://…")` or `https.request` needs nothing from
here. Perry follows Node.js; the page names the rules, the algorithms and what is missing.

A server needs its key and certificate in PEM form:

```typescript,no-test
{{#include ../../examples/stdlib/http/snippets.ts:node-https-server}}
```

To trust your own authority in a client:

```typescript,no-test
import https from "node:https";
import { readFileSync } from "node:fs";

https.get("https://internal.example.com/", { ca: readFileSync("my-ca.pem") }, (response) => {
  console.log(response.statusCode);
});
```

**Missing:** TLS 1.0 and 1.1, CBC and DHE ciphers, SHA-1 signatures, the P-521 curve for the key
exchange, Ed448 certificates, and the options `crl`, `pskCallback`, `clientCertEngine` and
`privateKeyEngine`.

## Server certificates a client accepts

`tls.connect`, `https.request` / `https.get` and `http2.connect` accept and
refuse a server's certificate as Node does, and a refusal has Node's `err.code`:

- `ca` replaces the default roots, which are the operating system's. A falsy
  `ca` (`undefined`, `null`, `""`, `0`) keeps them; `[]` trusts nothing.
- The chain must end in a self-signed certificate that is trusted. An
  intermediate alone in `ca` is not enough.
- Every issuer must be a CA whose key usage, when present, allows signing. A
  server's own certificate may be a CA too.
- A certificate that cannot be read, or with an extension that cannot, makes no
  chain.
- The host is compared with the DNS names of the certificate, or with its Common
  Name when it lists none. One `*` may stand for part of the first label, when at
  least two labels follow it. A `checkServerIdentity` function replaces this
  comparison, and is called only for a trusted chain. `http2.connect` calls it
  before any request leaves.
- Only `rejectUnauthorized: false` accepts a server that Node would refuse; any
  other value, such as `0`, checks it.
- `fetch` and `WebSocket` trust what `tls.setDefaultCACertificates()` sets, from
  the next connection on.
- With `rejectUnauthorized: false` the connection opens and
  `socket.authorizationError` holds the code. A certificate that cannot be read
  ends the connection all the same.
- The error for another host's certificate, `ERR_TLS_CERT_ALTNAME_INVALID`, has
  `reason`, `host` and `cert`.
- TLS options of an `https.Agent` win over the same options of the request.
- A `secureContext` replaces the options that `tls.createSecureContext` takes, such
  as `ca`, `cert`, `key` and the versions: the same options beside it do nothing.
- `minVersion`, `maxVersion`, `secureProtocol`, `tls.DEFAULT_MIN_VERSION` and
  `tls.DEFAULT_MAX_VERSION` limit the versions. A client left without TLS 1.2 and
  1.3 fails with `ERR_SSL_NO_PROTOCOLS_AVAILABLE`.
- `tls.setDefaultCACertificates()`, `tls.DEFAULT_CIPHERS` and
  `tls.DEFAULT_ECDH_CURVE` count for `https` requests too. The last two do not
  reach `fetch` and `WebSocket`.

`fetch` and `WebSocket` judge a certificate by the same rules. They trust
Mozilla's roots and those of `NODE_EXTRA_CA_CERTS`.

A client certificate is given as `cert` and `key`, each one text or an array with
one of each type, or as `pfx`. A key can be encrypted, with its `passphrase`
beside it or in `{ pem, passphrase }`, when it is a PKCS#8 file (`BEGIN ENCRYPTED
PRIVATE KEY`); the older format with a `Proc-Type` line throws
`ERR_FEATURE_UNAVAILABLE_ON_PLATFORM`.

These options choose the algorithms, with OpenSSL's names and errors:

| Option | What Perry has |
| --- | --- |
| `ciphers`, TLS 1.3 | `TLS_AES_256_GCM_SHA384`, `TLS_CHACHA20_POLY1305_SHA256`, `TLS_AES_128_GCM_SHA256` |
| `ciphers`, TLS 1.2 | `ECDHE-ECDSA-` and `ECDHE-RSA-` with `AES256-GCM-SHA384`, `AES128-GCM-SHA256` and `CHACHA20-POLY1305` |
| `sigalgs` | RSA PKCS#1 and RSA-PSS with SHA-256, SHA-384 or SHA-512, ECDSA with P-256, P-384 or P-521 (no server key can be P-521), Ed25519 |
| `ecdhCurve` | X25519, P-256 and P-384 |
| `secureOptions` | `SSL_OP_NO_TLSv1_2` and `SSL_OP_NO_TLSv1_3`; nothing else in it changes what a client accepts |

Anything else OpenSSL has, such as CBC and DHE ciphers, SHA-1 signatures, the
P-521 curve and ML-KEM, is left out of a list as if the server did not support it. A list with
nothing left throws. So does a security level above 2 (`@SECLEVEL=3`).

A client with a `crl`, a `pskCallback`, a `clientCertEngine` or a
`privateKeyEngine` throws: Perry supports none of them.

`socket.getPeerCertificate(true)` and the certificate that `checkServerIdentity`
receives have an `issuerCertificate`: the issuer among the certificates the
server sent, else among the trusted ones. A self-signed certificate is its own
issuer, and one whose issuer is unknown has no such property. Unlike Node, Perry
does not take a certificate for the issuer because it has the issuer's name: its
key must have made the signature. Only on a connection that is not `authorized`
can an issuer appear whose signature Perry has no algorithm to check. The default roots
are the operating system's, so a chain can end in a root that Node's own list
does not have; pin the server's or an intermediate's `fingerprint256` rather than
the last certificate when `ca` is not set.

Not supported: a peer whose certificate has an Ed448 key is refused, even with
`rejectUnauthorized: false`. Perry cannot check that it holds the key, so its
certificate could be a copy of another server's.

## Client certificates a server accepts

`https.createServer`, `http2.createSecureServer` and `tls.createServer` ask a
client for a certificate with `requestCert: true`, and judge it as Node does:

- A client without a certificate, or with one that does not lead to `ca`, is
  refused with `'tlsClientError'`. With `rejectUnauthorized: false` it is let
  in: check `authorized` and `authorizationError` on its socket.
- Without `requestCert`, `authorized` is always `false`.
- `ca` follows the rules above, and without it a client certificate must lead to
  the operating system's roots.
- `server.setSecureContext()` and `server.addContext()` replace the certificate
  and the `ca` for the connections after them. A resumed session is judged again.
- `requestCert` and `rejectUnauthorized` do not count in `setSecureContext` or
  `addContext`. `https` and `http2` servers take only own options; `tls` servers
  also take inherited ones.
- A context given to `addContext` serves the certificate of its last `key` and
  judges with its own `ca`, or with the default roots. Without a certificate for
  that key it is ignored: the server's certificate and `ca` stay.
- `setSecureContext` takes options. As in Node, a `SecureContext` has none, and
  after it every handshake fails.
- In a name given to `addContext`, `*` stands for any characters but a dot, and
  the last name that matches wins. A name with `(`, `)` or `|` throws
  `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM`.

`key` and `cert` may be arrays with a pair of each type (RSA, ECDSA, Ed25519):
each client gets the certificate that it can check. A `pfx` and a key with a
`passphrase` work as in a client.

`getPeerCertificate(true)` follows the rules above. Its trusted issuers are those
of the context that judged the client, also after `addContext`, where Node looks
in the server's first context.

`minVersion`, `maxVersion` and `secureProtocol` limit the versions. Options that
allow neither TLS 1.2 nor 1.3 throw `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM`; Node
starts such a server, which refuses every modern client.

A client that leaves before the TLS handshake is finished is reported with
`'tlsClientError'` (`ECONNRESET`), and one that does not finish it in
`handshakeTimeout` milliseconds (120 seconds by default) is dropped with
`ERR_TLS_HANDSHAKE_TIMEOUT`. The same holds for `tls.createServer`, where Node
only reports the slow client and leaves its socket open.

`ciphers`, `sigalgs`, `ecdhCurve` and `secureOptions` limit the clients of a
server as in Node, with the algorithms of the table above. The server's order of
ciphers counts, unless `honorCipherOrder` is `false`. These options do nothing in a
context of `addContext()`, as in Node, but `setSecureContext()` replaces them.

The three kinds of server have `getTicketKeys()`, `setTicketKeys()` and the
options `ticketKeys` and `sessionTimeout`. Two Perry servers with the same 48
bytes resume each other's sessions; a Perry server and a Node one do not, because
their tickets have different formats. With `SSL_OP_NO_TICKET` no session is
resumed. `setSecureContext()` makes new random keys, which ends the sessions of the
old context, unless the server got `ticketKeys` as an option.

`getConnections(callback)` counts the open connections of every kind of server.

Not supported with `requestCert`: `crl` throws
`ERR_FEATURE_UNAVAILABLE_ON_PLATFORM`, because ignoring it would let in clients
that Node refuses. A `pskCallback` always throws. `dhparam`, `sessionIdContext`,
`certificateCompression` and `enableTrace` are ignored.

The three kinds of server ask their `SNICallback` about every client that sends a name,
and their `ALPNCallback` about every client that offers protocols, and hold the
handshake until both answered. The one that is asked second, `SNICallback` in TLS 1.3
and `ALPNCallback` in TLS 1.2, is not asked about a client that the first one refused.
The context of `SNICallback` serves the client and, with `requestCert`, judges it; an
error drops the client. `setKeyCert()` in `ALPNCallback` chooses the certificate of this
one client, but in TLS 1.3 the context of `SNICallback`, which is asked later, takes its
place. Unlike in Node, `SNICallback` is also asked about a client that resumes a
session.

## Secrets of a TLS connection

`socket.exportKeyingMaterial(length, label[, context])` gives the value of RFC 5705
(TLS 1.2) and RFC 8446 (TLS 1.3), the same at both ends and as in Node and OpenSSL.
It works on the sockets of `tls` and `https`, of clients and servers.

## Sessions of a client

With TLS 1.2, `getSession()` of a `tls.connect` socket gives a `Buffer` that the
`session` option of a later `tls.connect` takes, also as a latin1 string. Its bytes are
a random name, not OpenSSL's session: only the thread that got it can use it, and
another program cannot.

The connection resumes the session only with the `host`, `servername`, `ca`, client
certificate, `rejectUnauthorized`, `checkServerIdentity` function, `ALPNProtocols`,
versions and algorithms it was made with. Otherwise, and for a session that is unknown
or that the server refuses, it makes a full handshake. Node resumes it under other
options too, without the checks they ask for. Before Perry offers a session it verifies
the kept certificate again, and `checkServerIdentity` runs on a resumed connection too.

A thread keeps the 100 sessions used last, each for two hours after its last use. One
that the program never asked for is not kept.

With TLS 1.3 `getSession()` returns `undefined`. There is no `'session'` event and no
`setSession()`. `isSessionReused()` tells a client whether its connection resumed a
session, which an `https.Agent` does with its own; a server always reads `false`.

`getFinished()` and `getPeerFinished()` return `undefined`, as Node does before the
handshake, because Perry's TLS library does not give out their value. A program that
calls a method of the result has to check it first.
