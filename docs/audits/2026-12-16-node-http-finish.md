# HTTP/1 response completion: Node 26.12.1 and Perry

The reference is Node 26.12.1 on macOS arm64. The Perry baseline is
`a51c6802ab`, built with the release HTTP and net archives. This comparison
uses the default HTTP server, not the opt-in empty-request optimization.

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

For each form of Content-Length, alternate the baseline, candidate and Node
in forward/reverse order over 24 rounds of 20,000 keep-alive GETs at 50
connections. Warm up each process with 12,000 requests first. Check status,
body length and exact JSON bytes on every response.

| Length | Baseline req/s | Candidate req/s | Node req/s | Median paired change |
| --- | ---: | ---: | ---: | ---: |
| Number | 95,009 | 99,464 | 156,206 | +4.51% |
| String | 97,179 | 101,978 | 164,128 | +4.56% |

These are local medians, not a claim about other machines. User CPU per
request fell from 6.9 to 6.5 µs for numeric lengths and from 6.8 to 6.3 µs
for strings. Node used 2.5 and 2.3 µs respectively. Perry RSS stayed at
26 MiB. The two changes were measured together, not individually.

The HTTP and targeted runtime suites passed 237 and 258 tests respectively.
Of 336 parity cases, 295 passed on the baseline and 296 on the candidate.
Only the extended sized-exchange case changed status, from failure to pass.
The remaining 34 mismatches, two compile failures and four Node failures
were present in both runs.

## Held-check discrepancy on macOS

With one manifest, the baseline and candidate archives reported 761 and
762 findings. The additional finding attributes EventTarget dispatch to
`%AsyncIteratorPrototype%[Symbol.asyncIterator]`. Inspect the Mach-O
relocation for the function-info symbol, not just the shortened witness:

| Archive | Object | Function-info offset in `__DATA,__const` | Target |
| --- | --- | --- | --- |
| Baseline | CGU 05 | 0x12fd0 | iterator_proto_symbol_iterator_thunk |
| Candidate | CGU 02 | 0xc388 | iterator_proto_symbol_iterator_thunk |

Both point to the same identity body, which only returns its receiver
(`perry-runtime/src/object/iterator_prototypes.rs`). The candidate object
also has a **different** relocation to `event_target::prototype::abort`
at 0x74d8 in that section. The analyzer collects targets by section
(`perry-gc-effects/src/archive.rs`, `graph.rs`), and `births.rs::body_nodes`
falls back to those targets when there is no separate symbol for a folded
body. This explains the extra reported edge without a call in the iterator
body. The check still failed; no baseline or analyzer was changed.
