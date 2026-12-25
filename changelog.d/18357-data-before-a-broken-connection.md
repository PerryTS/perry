## Summary

Bytes that a socket had sent or received before its connection broke are no longer lost, and a socket can be read with `for await` and `pipe()` as in Node.

- **#18247**: a write that meets a reset connection reports its error after the reader got what the peer had sent, instead of destroying the socket first.
- **#18248**: `write()` hands the bytes to the kernel at once on accepted TLS sockets, and `destroy()` sends the writes that wait behind it.
- `for await` over a socket pauses it between chunks, so it does not read ahead. It also works on the accepted sockets of a TLS server, and leaving the loop destroys the socket. `pipe()` starts a paused source. (Refs #18337, which #18329 fixes.)
- **#18327**: `resetAndDestroy()` works on the raw socket under `tls.connect({ socket })` and is refused on the TLS socket above it. The raw socket emits its own `'connect'`.

## Related issue

Fixes #18247
Fixes #18248
Refs #18337
Fixes #18327

## Type of change

- [x] Bug fix

## Platforms

- [x] All platforms

Tested on: macOS 27 arm64. The checks for unread data and the immediate send are Unix only; Windows keeps its present behaviour.

## Changes

- `perry-runtime`: `turnloop_net` (`write_queue.rs`, `mod.rs`, `transport.rs`) and `node_stream/async_iterator.rs`
- `perry-ext-net`: `payload_io.rs`, `payload_pipe.rs`, `payload_reset.rs`
- `perry-stdlib`: `tls.rs`, `tls/flow.rs`, `tls/dispatch.rs`

#18329 merges first. Both change `iterator_ensure_attached`: with this change its `resume()` call there is no longer needed.

High risk: this changes the order of errors and data on every socket, and when a write reaches the kernel.

## Test plan

The programs of #18247 and #18248 with 3,000 connections each, three times: 0 lost. Before: up to 3 and 5 lost of 3,000.

```bash
scripts/dev_build.sh test perry-runtime turnloop_net   # 30 passed
scripts/dev_build.sh test perry-runtime net_transport  # 33 passed
scripts/dev_build.sh test perry-ext-net                # 92 passed
scripts/dev_build.sh test perry-stdlib tls             # 22 passed
PERRY_BIN=target/perry-dev/perry python3 scripts/parity.py run node-suite/net node-suite/tls node-suite/https node-suite/http2 --mode auto --jobs 5
```

Parity on the head of the pull request based on this one: 549 pass, 41 differ, all of them in the macOS snapshot. `net/validation/listen-options` now passes there.

The three new unit tests fail without the change, and the four new parity cases fail on `main`.

- [x] Added or updated a test in the layer that owns it: a unit test beside the code, `crates/*/tests/`, or a parity case under `tests/parity/` (see tests/README.md)
- [ ] `scripts/run_lint_gates.sh` passes: see below

## Checklist

- [x] I have NOT bumped the workspace version or edited CHANGELOG.md
- [x] A change under `crates/` adds `changelog.d/<PR-number>-<slug>.md` (or the PR is labelled `skip-changelog`)
- [x] My commits follow the `feat:` / `fix:` / `docs:` / `chore:` prefix convention
- [x] I've read [CONTRIBUTING.md](../CONTRIBUTING.md) and agree to the [Code of Conduct](../CODE_OF_CONDUCT.md)
