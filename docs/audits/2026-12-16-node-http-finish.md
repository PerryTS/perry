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

| Observation | Node | Perry before |
| --- | --- | --- |
| Empty GET: flowing at finish, then request event | null, end | true, resume |
| Method called on the wrapped GET | read(0) | resume() |
| POST with five buffered bytes | true, resume | true, resume |
| Same internal listener on the next response | yes | no |

The program case in `tests/parity/node-suite/http/server-response/sized-exchange-paths.ts`
also checks separate connections to the same server. This is a lifecycle
comparison, not evidence that unread bodies account for the entire CPU gap.

## What Perry does now

Perry uses one listener per typed server, held by its traced child,
not a process-wide JS pointer. It matches the four observations above on the
same server. Node shares the function at module scope; cross-server identity
is not claimed. A paused empty request emitted `end` without `resume` in
both Node and Perry. With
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
difference matters. "Main" is `aa37001b63`, the commit merged into this
change. Medians of five rounds of 12,000 requests per case.

| Case | Main, instructions | This change | Instructions | Requests per second |
| --- | ---: | ---: | ---: | ---: |
| GET, numeric length | 306,203 | 258,882 | -15.5% | 54,969 to 64,605 |
| GET, string length | 306,635 | 259,436 | -15.4% | 55,870 to 64,702 |
| POST, 256-byte body | 395,781 | 363,249 | -8.1% | 40,800 to 46,295 |
| GET, chunked | 386,311 | 341,318 | -11.6% | 46,026 to 51,467 |

Resident memory is the same on both sides: 20 MiB for the POST, 15 MiB for the
rest. Node 26.12.1 answers 108,000 to 133,000 requests per second on the same
machine, with 60 MiB.

Adding one part at a time shows what each contributes to the reduction (three
rounds of 10,000 requests):

| Case | Runtime | + `perry-ext-http` | + `perry-ext-net` |
| --- | ---: | ---: | ---: |
| GET, numeric length | 11.8% | 12.8% | 15.5% |
| GET, string length | 11.7% | 12.7% | 15.4% |
| POST, 256-byte body | 5.0% | 5.9% | 7.9% |
| GET, chunked | 9.0% | 9.6% | 11.3% |
