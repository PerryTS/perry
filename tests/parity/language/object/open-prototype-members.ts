// Built-in prototypes the lock (DEC 250) leaves open, because a call on their
// instances can reach a replaced member: the store, the redefine and the delete
// work, and a call through an `any` parameter, an array element or a computed key
// runs the program's member, as in node.
const G: any = globalThis;
function attempt(label: string, f: () => any) {
  try { console.log(label, String(f())); } catch (e: any) { console.log(label, e.name); }
}
const viaKey = (o: any, k: any) => o[k]("a");
function probe(name: string, P: any, key: string, make: () => any, call: (o: any) => any) {
  const saved = Object.getOwnPropertyDescriptor(P, key)!;
  const before = make();
  P[key] = function () { return "mine"; };
  attempt(name + "." + key + " =", () => [call(before), call(make()), viaKey(make(), key)]);
  Object.defineProperty(P, key, { value: () => "defined", writable: true, configurable: true });
  attempt(name + "." + key + " define", () => [call(before), call(make()), viaKey(make(), key)]);
  attempt("delete " + name + "." + key, () => [delete P[key], typeof P[key], typeof before[key]]);
  Object.defineProperty(P, key, saved);
  attempt("restored " + name + "." + key, () => P[key] === saved.value);
}
function get(o: any) { return o.get("a"); }
probe("Headers", Headers.prototype, "get", () => new Headers({ a: "1" }), get);
probe("URLSearchParams", URLSearchParams.prototype, "get", () => new URLSearchParams("a=1"), get);
probe("ReadableStream", ReadableStream.prototype, "getReader", () => new ReadableStream(), (o: any) => o.getReader());
probe("TextDecoder", TextDecoder.prototype, "decode", () => new TextDecoder(), (o: any) => o.decode(new Uint8Array([104])));
probe("WeakRef", WeakRef.prototype, "deref", () => new WeakRef(G), (o: any) => o.deref());
probe("FinalizationRegistry", FinalizationRegistry.prototype, "unregister", () => new FinalizationRegistry(() => {}), (o: any) => o.unregister(G));
probe("DisposableStack", G.DisposableStack.prototype, "use", () => new G.DisposableStack(), (o: any) => o.use(null));
probe("AsyncDisposableStack", G.AsyncDisposableStack.prototype, "use", () => new G.AsyncDisposableStack(), (o: any) => o.use(null));
// The accessors of the same prototypes.
const own = (P: any, key: string, make: () => any) => {
  Object.defineProperty(P, key, { get() { return "mine"; }, configurable: true });
  attempt("define " + key, () => ((o: any, k: any) => o[k])(make(), key));
};
own(TextDecoder.prototype, "encoding", () => new TextDecoder());
own(ReadableStream.prototype, "locked", () => new ReadableStream());
own(G.DisposableStack.prototype, "disposed", () => new G.DisposableStack());
