## Summary

`listen()` of `tls` and `http2` servers takes the arguments Node takes. It is based on #18357; only the last commits are new.

- A `tls` server listens on the port of `listen({ port })`, and both kinds listen on a path, as an argument or an option.
- One reader of the arguments serves `net`, `tls` and `http2` servers: options, backlog, `signal`, and what is refused.
- A failed bind gives Node's `'error'` with `code`, `errno`, `syscall`, `address` and `port`, and a second `listen()` throws `ERR_SERVER_ALREADY_LISTEN`.
- `address()` of a server on a path is the path. A server closed before `'listening'` does not emit it.
- As in Node, the callback and the `signal` of a failed `listen()` stay on the server for the next one, a host that is no string throws, and an empty host is every address.
- A listener that cannot accept is closed and reported as a failed `listen()`, without its socket file.

Two differences from Node are deliberate and documented:

- An `http2` server keeps taking its host from `hostname`, and from a string after another argument; a `tls` server takes it from `listen({ port }, host)`. Node ignores them and listens on every address.
- `close()` removes only the socket file that the server created, also after `process.chdir()` or when another file replaced it. This covers `net`, `http` and `https` too.

## Related issue

Fixes #18336

## Type of change

- [x] Bug fix

## Platforms

- [x] All platforms

Tested on: macOS 27 arm64.

## Changes

- `perry-ext-net`: new `listen_args.rs`, used by `payload_server.rs`
- `perry-stdlib`: `tls.rs`, `tls/turnloop_server.rs`, `tls/event_pump.rs`
- `perry-ext-http`: `server/http2_server.rs`, `server/turnloop_h2/native_server.rs`, `server/server/deferred_events.rs`
- `perry-codegen`: `tls.Server.listen` passes all its arguments
- `docs/src/stdlib/http.md`: a section about `listen()`

High risk: how a server binds, which file `close()` deletes, and the signature of `js_tls_server_listen`.

## Test plan

```bash
scripts/dev_build.sh test perry-ext-net                # 95 passed
scripts/dev_build.sh test perry-stdlib tls             # 23 passed
scripts/dev_build.sh test perry-ext-http               # 266 passed
PERRY_BIN=target/perry-dev/perry python3 scripts/parity.py run node-suite/net node-suite/tls node-suite/https node-suite/http2 --mode auto --jobs 5
```

555 pass, 41 differ and 2 fail in Node, all of them in the macOS snapshot. `net/validation/listen-options` now passes and leaves the snapshot.

The two new parity cases fail on `main`.

- [x] Added or updated a test in the layer that owns it: a unit test beside the code, `crates/*/tests/`, or a parity case under `tests/parity/` (see tests/README.md)
- [ ] `scripts/run_lint_gates.sh` passes: the gates that need no compiler fail in the same places as on `main`, none in a file of this diff (macOS)
- [x] (CLI, stdlib or runtime API changed) Updated `docs/src/`

## Checklist

- [x] I have NOT bumped the workspace version or edited CHANGELOG.md
- [x] A change under `crates/` adds `changelog.d/<PR-number>-<slug>.md` (or the PR is labelled `skip-changelog`)
- [x] My commits follow the `feat:` / `fix:` / `docs:` / `chore:` prefix convention
- [x] I've read [CONTRIBUTING.md](../CONTRIBUTING.md) and agree to the [Code of Conduct](../CODE_OF_CONDUCT.md)
