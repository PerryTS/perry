# HTTP/1 response completion: Node 26.12.1 and Perry

The reference is Node 26.12.1 on macOS arm64. The lifecycle comparison was made
on 2026-12-16 against `a51c6802ab`; the measurements were repeated on
2026-12-24 against `main`. Both use the default HTTP server, not the opt-in
empty-request optimization.

## What happens after a small response

Node [combines the header with a string body when possible](https://github.com/nodejs/node/blob/v26.12.1/lib/_http_outgoing.js#L437-L464).
For a single final chunk, [the write completion invokes the finish path](https://github.com/nodejs/node/blob/v26.12.1/lib/_http_outgoing.js#L1263-L1373).
Perry already writes the fixed-length header and body together in
`perry-ext-http/src/server/response_lean.rs`. Combining those writes again
would not address the remaining cost.

Node [registers a shared finish listener](https://github.com/nodejs/node/blob/v26.12.1/lib/_http_server.js#L1330-L1408)
that reads the request from the response it is called on. The server
[drains an unread request before scheduling response close](https://github.com/nodejs/node/blob/v26.12.1/lib/_http_server.js#L1216-L1243).
The response close event does not imply a closed keep-alive socket.

The important distinction is in [IncomingMessage._dump](https://github.com/nodejs/node/blob/v26.12.1/lib/_http_incoming.js#L564-L580).
After removing data listeners, a complete, undestroyed message with zero
readable length gets a zero-byte read, not a resume. A pending body still
needs to flow. An [empty read after EOF](https://github.com/nodejs/node/blob/v26.12.1/lib/internal/streams/readable.js#L729-L749)
[queues end on the next-tick queue](https://github.com/nodejs/node/blob/v26.12.1/lib/internal/streams/readable.js#L2125-L2151).
The check at delivery matters: a listener may have put data back.

## Reproduction

On one keep-alive connection, return a two-byte response. In the response's
`finish` listener record `req.readableFlowing` and attach request `end` and
`resume` listeners. Record their calls up to response `close`. For the
second GET, wrap the request's `read` and `resume` methods before replying.
Compare the first `finish` listener by identity on successive responses.

| Observation | Node | Perry baseline |
| --- | --- | --- |
| Empty GET: flowing at finish, then request event | null, end | true, resume |
| Method called on the wrapped GET | read(0) | resume() |
| POST with five buffered bytes | true, resume | true, resume |
| Same internal listener on the next response | yes | no |

The program case in `tests/parity/node-suite/http/server-response/sized-exchange-paths.ts`
also checks separate connections to the same server. This is a lifecycle
comparison, not evidence that unread bodies account for the entire CPU gap.

## Local experiment

The candidate uses one listener per typed server, held by its traced child,
not a process-wide JS pointer. It matches the four observations above on the
same server. Node shares the function at module scope; cross-server identity
is not claimed. A paused empty request emitted `end` without `resume` in
both Node and the corrected Perry candidate. With
a `readable` listener the event order matched, but `readableFlowing` at
response finish was null in Perry and false in Node.

A `finish` listener of the program runs while the request's `end` is still
queued. If it puts data back with `unshift`, `end` waits until that data is
read. If it destroys the request, `end` is still emitted, unless an error was
given or `close` came first, as `endReadableNT` decides in Node.
`tests/parity/node-suite/http/server-response/request-changed-at-finish.ts`
compares these orders.

## Measurements

Retired instructions of the server process per request, from
`proc_pid_rusage`, after a warm-up of 8,000 requests. 50 keep-alive
connections, binaries alternated, the bytes of every response checked. Both
sides are `perry-dev` builds (runtime at `opt-level = 1`), so only the
difference matters. "Main" is `2fe4acdcd5`, 14 hours or less behind the merged
base, with small differences in the `node:http` and `node:net` code.

@@TABLE@@

Adding one part at a time shows what each contributes to the reduction:

| Case | Runtime | + `perry-ext-http` | + `perry-ext-net` |
| --- | ---: | ---: | ---: |
| GET, numeric length | 11.4% | 11.9% | 15.2% |
| GET, string length | 11.2% | 12.4% | 15.1% |
| POST, 256-byte body | 5.1% | 6.3% | 8.6% |
| GET, chunked | 8.6% | 9.5% | 11.5% |
