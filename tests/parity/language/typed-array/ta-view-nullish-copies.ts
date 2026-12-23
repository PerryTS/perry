"use strict";
// R-TA-SITE-NULLISH-VIEW with the per-copy union of R-TA-SITE-NULLISH: one
// copy of a site sees a `subarray` view, another copy of the same site sees
// only `undefined` (an object without the field) or `null`. The view copy
// takes the inline arm; the nullish copies throw node's TypeError at the
// access, after the side effects before it.
function attempt(name: string, f: () => unknown): void {
  try {
    console.log(name, f());
  } catch (e: any) {
    console.log(name, "threw", e instanceof TypeError);
  }
}
class Sink {
  bytes: Uint8Array;
  n = 0;
  constructor(size: number) {
    this.bytes = new Uint8Array(size + 2).subarray(1, size + 1);
  }
}
class Counter {
  n = 0;
}
class Cleared {
  bytes: Uint8Array | null = null;
  n = 0;
}
function emit(sink: any, count: number): number {
  const bytes = sink.bytes;
  let s = 0;
  for (let i = 0; i < count; i++) {
    sink.n++;
    bytes[i] = i + 250;
    s += bytes[i];
  }
  return s;
}
function peek(sink: any, i: number): number {
  return sink.bytes[i];
}
function bump(sink: any, i: number): number {
  return sink.bytes[i]++;
}
function emitAll(sink: Sink | Counter | Cleared, count: number): number {
  return emit(sink, count);
}
const sink = new Sink(6);
const counter = new Counter();
const cleared = new Cleared();
attempt("sink", () => emitAll(sink, 8));
attempt("counter", () => emitAll(counter, 8));
attempt("cleared", () => emitAll(cleared, 3));
attempt("counter, no store", () => emitAll(counter, 0));
attempt("peek sink", () => peek(sink, 2));
attempt("peek counter", () => peek(counter, 2));
attempt("peek cleared", () => peek(cleared, 2));
attempt("bump sink", () => bump(sink, 1));
attempt("bump counter", () => bump(counter, 1));

// A small reader inlined into a view caller and into nullish callers.
function at(d: Uint8Array, i: number): number {
  return d[i];
}
function sumView(d: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < d.length; i++) s += at(d, i);
  return s;
}
function readNone(): number {
  return at(undefined as any, 0);
}
function readNull(): number {
  return at(null as any, 1);
}
const base = new Uint8Array([5, 6, 7, 8, 9]);
attempt("sumView", () => sumView(base.subarray(1, 4)));
attempt("readNone", readNone);
attempt("readNull", readNull);
console.log(Array.from(sink.bytes).join(), sink.n, counter.n, cleared.n, base.join());
