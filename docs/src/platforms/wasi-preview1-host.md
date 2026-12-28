# The WASI Preview 1 Host Contract

What a program built with `--target wasi --wasi-preview 1` expects from the
application that runs it. Read this if you embed such a module in your own host.
To compile and run one with Wasmtime, [WASI](wasi.md) is enough.

## Host requirements

- A core-module host with `wasi_snapshot_preview1`.
- WebAssembly exception handling (the standard proposal, `try_table` and
  `throw_ref`). An old Wasmtime needs `-W exceptions=y`.
- No other imports unless the program was compiled with one of the opt-in
  extensions below.

## Without extensions

The module imports `wasi_snapshot_preview1` and nothing else, whatever Node
modules the program links. [WASI](wasi.md#what-works) lists what the program can
use.

Inbound TCP uses `sock_accept`, `sock_recv`, `sock_send` and `sock_shutdown` on
listeners the embedder pre-opens (see [Environment conventions](#environment-conventions)).
Plain Wasmtime does not implement these four calls (it reports
`ENOTSOCK`), so a module that serves TCP needs an embedder that does. Modules
that do not use sockets run on plain Wasmtime.

While the module is idle it waits in a single `poll_oneoff` over every open
socket, the signal stream, fd 0 once the program reads standard input, and the
next timer deadline. The reference host in `tests/integration/wasi/p1-host`
(Unix only) implements these calls over a single descriptor table. Start from it
when you write your own.

Fails with a documented error:

| Operation | Result |
| --- | --- |
| Outbound `net` connect, `dns.lookup` (no `perry_net`) | "not supported" (`ENOTSUP`), reported as the usual asynchronous socket error or lookup error |
| `listen()` with no pre-opened listener left | `EADDRNOTAVAIL` |
| `child_process` creation | catchable `ERR_NOT_SUPPORTED` |
| Memory discard (no `perry_host`) | no-op |

Preview 1 has no socket creation, `connect` or name resolution, and no way to
release memory pages. The extensions below add them, one compile setting each.

## Turning extensions on

| Compile setting | Imports of the output |
| --- | --- |
| default | `wasi_snapshot_preview1` only |
| `PERRY_WASM_NET=1` | adds `perry_net.tcp_connect`, `perry_net.sock_error`, `perry_net.resolve` |
| `PERRY_WASM_DISCARD=1` | adds `perry_host.discard_pages` |

Without a setting the runtime links import-free stubs for that extension
(outbound returns "not supported", discard is a no-op), so the module has no
such import and runs on a host that lacks it. The same runtime archive serves
every combination; the compile setting only decides which member is linked.
Both variables change the link and are part of the compile cache key.

## `perry_net` ABI

Every function returns an `i32` WASI errno (0 is success; the numbering is
`wasi_snapshot_preview1`'s `errno`, which is also wasi-libc's). Pointers are
wasm32 linear-memory offsets (`u32`), all integers in memory are
little-endian, and out-parameters are `u32`.

| Import | Signature | Purpose |
| --- | --- | --- |
| `perry_net.tcp_connect` | `(addr_ptr, addr_len, fd_out_ptr) -> errno` | Start a non-blocking outbound connection |
| `perry_net.sock_error` | `(fd, err_out_ptr) -> errno` | Result of the pending connection |
| `perry_net.resolve` | `(host_ptr, host_len, family, fd_out_ptr) -> errno` | Name lookup for `dns.lookup` |

### `tcp_connect`

`addr` is UTF-8 `host:port`, where `host` is a name, an IPv4 literal or a
bracketed IPv6 literal (`[::1]:80`); the string is split at the last colon.
The call never blocks and the host resolves names asynchronously.

On success `*fd_out` is a new non-blocking stream-socket fd whose resolution
and connection are in progress. The guest owns it and must `fd_close` it.
Closing it before completion cancels the resolution and any connection
attempt. The host tries resolved addresses in order.

Readiness: `poll_oneoff` reports the fd ready (writable) only once the
connection has succeeded or failed, never while resolving or connecting.

### `sock_error`

After the fd is reported ready, `*err_out` is the final result: 0 when
connected, otherwise an errno. While the connection is still pending the call
returns `EINPROGRESS` (26).

A name-resolution failure of any kind (not found, temporary failure, any other
reason) is reported as the reserved value **2000**, outside the errno range.
Perry maps it to `ENOTFOUND` with syscall `getaddrinfo`, as libuv does. A host
that resolved the name but could not reach it reports the real errno
(`ECONNREFUSED`, `EHOSTUNREACH`, and so on), not 2000.

### `resolve`

`family` is 0 (any), 4 or 6. `*fd_out` is a guest-owned, non-blocking,
readable byte stream: `fd_read` may return `EAGAIN` and `poll_oneoff` reports
`FD_READ` readiness. Closing it early cancels the lookup. Read it with
`fd_read`, not `sock_recv`.

The stream is a status byte followed by zero or more 17-byte records, and its
EOF ends the answer:

| Part | Meaning |
| --- | --- |
| byte 0 | status: 0 ok, 1 not found, 2 temporary failure, 3 other |
| record | family byte (4 or 6), then 16 address bytes |

An IPv4 address is its 4 octets followed by 12 zero bytes; an IPv6 address is
its 16 octets. An empty stream with status 0 is treated as status 3.

`resolve` serves only the synchronous `dns.lookup`: the guest waits on the fd
with `poll_oneoff`, so the call blocks the thread until the answer, as the
0.2 resolver does. Connections made by `net` use `tcp_connect` and do not block.

### Rights the embedder grants

| fd | Rights |
| --- | --- |
| listener | `FD_FDSTAT_SET_FLAGS`, `SOCK_ACCEPT`, `POLL_FD_READWRITE`; `fd_fdstat_get` reports `socket_stream` |
| accepted or `tcp_connect` stream | `FD_READ`, `FD_WRITE`, `SOCK_SHUTDOWN`, `POLL_FD_READWRITE`, `FD_FDSTAT_SET_FLAGS` |
| `resolve` stream, signal stream | `FD_READ`, `POLL_FD_READWRITE`, `FD_FDSTAT_SET_FLAGS` |

## `perry_host.discard_pages`

`discard_pages(ptr: i32, len: i32) -> i32` offers freed, 4 KiB-aligned pages
back to the host (for example with `madvise`). The return value is:

- `1`: the range now reads as zero. The runtime may rely on that.
- `0`: the host did nothing. The runtime stops calling.

Contract for the host:

- `ptr` and `len` are multiples of 4096. A call that is empty or not aligned
  may be answered `0`.
- A range outside linear memory is a bug of the caller, so the host traps.
- On `1` every byte of the range reads as zero; the runtime does not clear it
  again. Pages the guest does not offer are never touched.
- The memory stays mapped and the size of the linear memory does not change.
  The call frees host pages, not address space.
- Answering `0` once is final: the runtime does not call again in that
  process, so a host that cannot discard can say so on the first call.

What the runtime offers, only in a module built with `PERRY_WASM_DISCARD=1`:

- Freed arena blocks and the tail of a resizable `ArrayBuffer` that shrinks
  by at least 64 KiB.
- Freed `malloc` blocks of 64 KiB or more, which the allocator first keeps for
  reuse (at most 8 MiB). A block is released to the host when the keep list
  evicts it, when the program has been idle for a second, or when the list
  overflows. A block taken from the keep list by `calloc` is cleared first.
- Only whole pages inside a range are offered; the partial pages at its edges
  stay with the guest.

## Environment conventions

These need no import; they are part of every module.

- `PERRY_LISTEN_FDS`: comma-separated fds of pre-opened listening sockets.
  Each `listen()` claims the next unclaimed one in order and ignores the
  requested port. When none is left, `listen()` fails with `EADDRNOTAVAIL`.
  Without the variable the runtime scans fds 3 to 63 for stream sockets.
- `PERRY_LISTEN_ADDRS`: the bound addresses of those listeners, in the same
  order (`ip:port` or `[v6]:port`), reported by `server.address()`.
- `PERRY_SIGNAL_FD`: a readable byte stream. Each byte is a Perry-defined
  signal number, independent of the host OS:

  | Byte | Signal |
  | --- | --- |
  | 1 | `SIGHUP` |
  | 2 | `SIGINT` |
  | 10 | `SIGUSR1` |
  | 12 | `SIGUSR2` |
  | 15 | `SIGTERM` |

  The host maps its native signals to these numbers. A byte is delivered to
  `process.on(...)` listeners. With no listener, all but `SIGUSR1` end the
  process with exit status 128 plus the number, as in Node; `SIGUSR1` is
  ignored. Other bytes are ignored.

The runtime sets `O_NONBLOCK` (`fd_fdstat_set_flags`) on every adopted listener
and on the signal fd; if that fails, `listen()` reports the error and the
signal stream is disabled. Connections it accepts are requested non-blocking
through `sock_accept`'s flags. When `fd_read` on the signal fd returns 0
(EOF), the runtime removes it from the poll set, closes it and never polls it
again.
