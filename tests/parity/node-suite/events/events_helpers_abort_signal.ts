// Node treats `AbortSignal` as an `EventTarget`, so the module-level `node:events` helpers accept
// one:
// The statically-typed form (`c.signal.addEventListener(...)`) lowers to the
// native call directly. Minified SDK code stores the signal in an UNTYPED
// local, so the method resolves through dynamic property/method dispatch —
// which returned undefined and threw `addEventListener is not a function`.
const c = new AbortController();
const s: any = c.signal;

process.stdout.write("typeof=" + typeof s.addEventListener);

let fired = 0;
const onAbort = () => { fired++; };
s.addEventListener("abort", onAbort, { once: true }); // 3-arg SDK shape
s.addEventListener("abort", () => { fired += 10; });  // 2-arg shape

// removeEventListener through the dynamic receiver too.
const removed = () => { fired += 100; };
s.addEventListener("abort", removed);
s.removeEventListener("abort", removed);

// throwIfAborted: no-op while pending.
s.throwIfAborted();
process.stdout.write(" preAbortFired=" + fired);

c.abort();
process.stdout.write(" postAbortFired=" + fired);

// throwIfAborted now throws.
let threw = false;
try { s.throwIfAborted(); } catch { threw = true; }
process.stdout.write(" throwIfAborted=" + threw + "\n");
