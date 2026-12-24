// The error an aborted stream is destroyed with: an AbortError whose cause is the reason.
import { addAbortSignal, finished, PassThrough, Readable } from "node:stream";

const show = (name: string) => (error: any) =>
  console.log(name, error instanceof Error, error?.name, error?.code, error?.message, error?.cause?.name ?? error?.cause);
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

const one = new AbortController();
finished(addAbortSignal(one.signal, new PassThrough()), show("finished:"));
one.abort();
await sleep(5);

const two = new AbortController();
addAbortSignal(two.signal, new PassThrough()).on("error", show("listener:"));
two.abort("a reason");
await sleep(5);

addAbortSignal(AbortSignal.abort("before"), new PassThrough()).on("error", show("aborted before:"));
await sleep(5);

finished(addAbortSignal(AbortSignal.timeout(5), new PassThrough()), show("timeout:"));
await sleep(40);

const four = new AbortController();
const waiting = addAbortSignal(four.signal, new Readable({ read() {} }));
setTimeout(() => four.abort(), 5);
try {
  for await (const _chunk of waiting);
} catch (error) {
  show("for await:")(error);
}

const option = new AbortController();
finished(new PassThrough({ signal: option.signal }), show("option:"));
option.abort();
