// A class another module keeps to itself does not take the place of a built-in
// class of its name, whether the module extends it or constructs it (#17836).
import { EventEmitter, EventEmitterAsyncResource } from "node:events";
import { AsyncLocalStorage, AsyncResource } from "node:async_hooks";
import { Duplex, PassThrough, Readable, Transform, Writable } from "node:stream";
import * as own from "./fixtures/private_parents_named_like_builtins.ts";
import { Deep, Holder, ReadableChild, WritableChild, DuplexChild, TransformChild, PassThroughChild, EventEmitterChild, EventEmitterAsyncResourceChild, AsyncLocalStorageChild, AsyncResourceChild, ReadableStreamChild, WritableStreamChild, TransformStreamChild, RequestChild, ResponseChild, HeadersChild, RegExpChild, PromiseChild, WeakMapChild, EventTargetChild } from "./fixtures/private_parents_named_like_builtins.ts";

const yes = (f: () => unknown) => { try { return String(f()); } catch (e: any) { return "throws " + e?.name; } };
function check(name: string, native: any, sub: any, child: any, args: any[]) {
  const x = new sub(...args), n = new native(...args), c = new child();
  console.log(name, x instanceof native, n instanceof native, Object.getPrototypeOf(sub) === native, typeof x.own, typeof n.own, x.mine(), c.own(), c.b, c instanceof native, JSON.stringify(c));
}
class MyReadable extends Readable { mine() { return "mine"; } }
check("Readable", Readable, MyReadable, ReadableChild, []);
console.log(yes(() => new Readable() instanceof Readable));
class MyWritable extends Writable { mine() { return "mine"; } }
check("Writable", Writable, MyWritable, WritableChild, []);
console.log(yes(() => new Writable() instanceof Writable));
class MyDuplex extends Duplex { mine() { return "mine"; } }
check("Duplex", Duplex, MyDuplex, DuplexChild, []);
console.log(yes(() => new Duplex() instanceof Duplex));
class MyTransform extends Transform { mine() { return "mine"; } }
check("Transform", Transform, MyTransform, TransformChild, []);
console.log(yes(() => new Transform() instanceof Transform));
class MyPassThrough extends PassThrough { mine() { return "mine"; } }
check("PassThrough", PassThrough, MyPassThrough, PassThroughChild, []);
console.log(yes(() => new PassThrough() instanceof PassThrough));
class MyEventEmitter extends EventEmitter { mine() { return "mine"; } }
check("EventEmitter", EventEmitter, MyEventEmitter, EventEmitterChild, []);
console.log(yes(() => new EventEmitter() instanceof EventEmitter));
class MyEventEmitterAsyncResource extends EventEmitterAsyncResource { mine() { return "mine"; } }
check("EventEmitterAsyncResource", EventEmitterAsyncResource, MyEventEmitterAsyncResource, EventEmitterAsyncResourceChild, [{ name: "n" }]);
console.log(yes(() => new EventEmitterAsyncResource({ name: "n" } as any) instanceof EventEmitterAsyncResource));
class MyAsyncLocalStorage extends AsyncLocalStorage<any> { mine() { return "mine"; } }
check("AsyncLocalStorage", AsyncLocalStorage, MyAsyncLocalStorage, AsyncLocalStorageChild, []);
console.log(yes(() => new AsyncLocalStorage() instanceof AsyncLocalStorage));
class MyAsyncResource extends AsyncResource { mine() { return "mine"; } }
check("AsyncResource", AsyncResource, MyAsyncResource, AsyncResourceChild, ["T"]);
console.log(yes(() => new AsyncResource("T" as any) instanceof AsyncResource));
class MyReadableStream extends ReadableStream { mine() { return "mine"; } }
check("ReadableStream", ReadableStream, MyReadableStream, ReadableStreamChild, []);
console.log(yes(() => new ReadableStream() instanceof ReadableStream));
class MyWritableStream extends WritableStream { mine() { return "mine"; } }
check("WritableStream", WritableStream, MyWritableStream, WritableStreamChild, []);
console.log(yes(() => new WritableStream() instanceof WritableStream));
class MyTransformStream extends TransformStream { mine() { return "mine"; } }
check("TransformStream", TransformStream, MyTransformStream, TransformStreamChild, []);
console.log(yes(() => new TransformStream() instanceof TransformStream));
class MyRequest extends Request { mine() { return "mine"; } }
check("Request", Request, MyRequest, RequestChild, ["http://a.b/"]);
console.log(yes(() => new Request("http://a.b/" as any) instanceof Request));
class MyResponse extends Response { mine() { return "mine"; } }
check("Response", Response, MyResponse, ResponseChild, []);
console.log(yes(() => new Response() instanceof Response));
class MyHeaders extends Headers { mine() { return "mine"; } }
check("Headers", Headers, MyHeaders, HeadersChild, []);
console.log(yes(() => new Headers() instanceof Headers));
class MyRegExp extends RegExp { mine() { return "mine"; } }
check("RegExp", RegExp, MyRegExp, RegExpChild, []);
console.log(yes(() => new RegExp() instanceof RegExp));
class MyPromise extends Promise<any> { mine() { return "mine"; } }
check("Promise", Promise, MyPromise, PromiseChild, [(r: any) => r(1)]);
console.log(yes(() => new Promise((r: any) => r(1) as any) instanceof Promise));
class MyWeakMap extends WeakMap<any, any> { mine() { return "mine"; } }
check("WeakMap", WeakMap, MyWeakMap, WeakMapChild, []);
console.log(yes(() => new WeakMap() instanceof WeakMap));
class MyEventTarget extends EventTarget { mine() { return "mine"; } }
check("EventTarget", EventTarget, MyEventTarget, EventTargetChild, []);
console.log(yes(() => new EventTarget() instanceof EventTarget));
class Sub extends Deep { s = 3; own() { return super.own() + "sub" + this.s + this.c + this.b + this.v; } }
class Star extends own.ReadableChild { q = 4; }
const h = new Holder();
console.log(new Sub().own(), JSON.stringify(new Sub()), new Star().own(), new Star().q, h.r.own(), h.q.own(), h.make().own(), new ReadableChild().constructor.name, Object.getPrototypeOf(ReadableChild).name);

class Source extends Readable { n = 0; _read() { this.push(this.n < 3 ? String(this.n++) : null); } }
class Sink extends Writable { got = ""; _write(c: any, _e: any, done: any) { this.got += c; done(); } }
const sink = new Sink();
new Source().pipe(new PassThrough()).pipe(sink).on("finish", () => console.log("piped", sink.got));
class Bus extends EventEmitter { seen = 0; }
const bus = new Bus(); bus.on("x", (n) => { bus.seen += n; }); bus.emit("x", 2);
class Store extends AsyncLocalStorage<number> { label = "s"; }
const store = new Store(); store.run(5, () => console.log(bus.seen, store.getStore(), store.label));
