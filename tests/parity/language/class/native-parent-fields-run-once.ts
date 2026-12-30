import { AsyncLocalStorage, AsyncResource } from "node:async_hooks";
import { EventEmitterAsyncResource } from "node:events";
import http from "node:http";
import net from "node:net";
import { Duplex, PassThrough, Readable, Transform, Writable } from "node:stream";

// For each native class: A extends it and writes no constructor, B extends A
// the same way, C extends B and writes one, D extends C. Every field runs once,
// after the native constructor and in the order of the chain.
let runs = 0;
const key = {};
const t = (label: string, f: () => any) => {
  runs = 0;
  try {
    const o = f();
    console.log(label, runs, String([o.a, o.b, o.c, o.d]), Object.keys(o).filter((k) => /^[abcd]$/.test(k)).join());
  } catch (e: any) { console.log(label, "THROW", e.name, e.message); }
};

class ErrA extends Error { a = (runs++, this.message); }
class ErrB extends ErrA { b = [this.a, runs++]; }
class ErrC extends ErrB { constructor(m: any) { super(m); } c = [this.b.length, runs++]; }
class ErrD extends ErrC { d = this.c[0]; }
t("Error A", () => new ErrA("m"));
t("Error B", () => new ErrB("m"));
t("Error C", () => new ErrC("m"));
t("Error D", () => new ErrD("m"));

class TyA extends TypeError { a = (runs++, this.message); }
class TyB extends TyA { b = [this.a, runs++]; }
class TyC extends TyB { constructor(m: any) { super(m); } c = [this.b.length, runs++]; }
class TyD extends TyC { d = this.c[0]; }
t("TypeError A", () => new TyA("m"));
t("TypeError B", () => new TyB("m"));
t("TypeError C", () => new TyC("m"));
t("TypeError D", () => new TyD("m"));

class MpA extends Map<any, any> { a = (runs++, this.size); }
class MpB extends MpA { b = [this.a, runs++]; }
class MpC extends MpB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class MpD extends MpC { d = this.c[0]; }
t("Map A", () => new MpA([[1, 1]]));
t("Map B", () => new MpB([[1, 1]]));
t("Map C", () => new MpC([[1, 1]]));
t("Map D", () => new MpD([[1, 1]]));

class StA extends Set<any> { a = (runs++, this.size); }
class StB extends StA { b = [this.a, runs++]; }
class StC extends StB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class StD extends StC { d = this.c[0]; }
t("Set A", () => new StA([1, 2]));
t("Set B", () => new StB([1, 2]));
t("Set C", () => new StC([1, 2]));
t("Set D", () => new StD([1, 2]));

class WmA extends WeakMap<any, any> { a = (runs++, this.has(key)); }
class WmB extends WmA { b = [this.a, runs++]; }
class WmC extends WmB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class WmD extends WmC { d = this.c[0]; }
t("WeakMap A", () => new WmA([[key, 1]]));
t("WeakMap B", () => new WmB([[key, 1]]));
t("WeakMap C", () => new WmC([[key, 1]]));
t("WeakMap D", () => new WmD([[key, 1]]));

class ArA extends Array<any> { a = (runs++, this.length); }
class ArB extends ArA { b = [this.a, runs++]; }
class ArC extends ArB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class ArD extends ArC { d = this.c[0]; }
t("Array A", () => new ArA(3));
t("Array B", () => new ArB(3));
t("Array C", () => new ArC(3));
t("Array D", () => new ArD(3));

class PrA extends Promise<any> { a = (runs++, typeof this.then); }
class PrB extends PrA { b = [this.a, runs++]; }
class PrC extends PrB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class PrD extends PrC { d = this.c[0]; }
t("Promise A", () => new PrA((r: any) => r(1)));
t("Promise B", () => new PrB((r: any) => r(1)));
t("Promise C", () => new PrC((r: any) => r(1)));
t("Promise D", () => new PrD((r: any) => r(1)));

class U8A extends Uint8Array { a = (runs++, this.length); }
class U8B extends U8A { b = [this.a, runs++]; }
class U8C extends U8B { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class U8D extends U8C { d = this.c[0]; }
t("Uint8Array A", () => new U8A(4));
t("Uint8Array B", () => new U8B(4));
t("Uint8Array C", () => new U8C(4));
t("Uint8Array D", () => new U8D(4));

class FlA extends Float64Array { a = (runs++, this.byteLength); }
class FlB extends FlA { b = [this.a, runs++]; }
class FlC extends FlB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class FlD extends FlC { d = this.c[0]; }
t("Float64Array A", () => new FlA(2));
t("Float64Array B", () => new FlB(2));
t("Float64Array C", () => new FlC(2));
t("Float64Array D", () => new FlD(2));

class DaA extends Date { a = (runs++, this.getTime()); }
class DaB extends DaA { b = [this.a, runs++]; }
class DaC extends DaB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class DaD extends DaC { d = this.c[0]; }
t("Date A", () => new DaA(5));
t("Date B", () => new DaB(5));
t("Date C", () => new DaC(5));
t("Date D", () => new DaD(5));

class ReA extends RegExp { a = (runs++, this.source); }
class ReB extends ReA { b = [this.a, runs++]; }
class ReC extends ReB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class ReD extends ReC { d = this.c[0]; }
t("RegExp A", () => new ReA("ab"));
t("RegExp B", () => new ReB("ab"));
t("RegExp C", () => new ReC("ab"));
t("RegExp D", () => new ReD("ab"));

class AbA extends ArrayBuffer { a = (runs++, this.byteLength); }
class AbB extends AbA { b = [this.a, runs++]; }
class AbC extends AbB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class AbD extends AbC { d = this.c[0]; }
t("ArrayBuffer A", () => new AbA(8));
t("ArrayBuffer B", () => new AbB(8));
t("ArrayBuffer C", () => new AbC(8));
t("ArrayBuffer D", () => new AbD(8));

class UrA extends URL { a = (runs++, this.host); }
class UrB extends UrA { b = [this.a, runs++]; }
class UrC extends UrB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class UrD extends UrC { d = this.c[0]; }
t("URL A", () => new UrA("http://x.y/z"));
t("URL B", () => new UrB("http://x.y/z"));
t("URL C", () => new UrC("http://x.y/z"));
t("URL D", () => new UrD("http://x.y/z"));

class UsA extends URLSearchParams { a = (runs++, this.get("q")); }
class UsB extends UsA { b = [this.a, runs++]; }
class UsC extends UsB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class UsD extends UsC { d = this.c[0]; }
t("URLSearchParams A", () => new UsA("q=1"));
t("URLSearchParams B", () => new UsB("q=1"));
t("URLSearchParams C", () => new UsC("q=1"));
t("URLSearchParams D", () => new UsD("q=1"));

class HdA extends Headers { a = (runs++, this.get("q")); }
class HdB extends HdA { b = [this.a, runs++]; }
class HdC extends HdB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class HdD extends HdC { d = this.c[0]; }
t("Headers A", () => new HdA({ q: "1" }));
t("Headers B", () => new HdB({ q: "1" }));
t("Headers C", () => new HdC({ q: "1" }));
t("Headers D", () => new HdD({ q: "1" }));

class EvA extends Event { a = (runs++, this.type); }
class EvB extends EvA { b = [this.a, runs++]; }
class EvC extends EvB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class EvD extends EvC { d = this.c[0]; }
t("Event A", () => new EvA("tick"));
t("Event B", () => new EvB("tick"));
t("Event C", () => new EvC("tick"));
t("Event D", () => new EvD("tick"));

class EtA extends EventTarget { a = (runs++, typeof this.addEventListener); }
class EtB extends EtA { b = [this.a, runs++]; }
class EtC extends EtB { constructor() { super(); } c = [this.b.length, runs++]; }
class EtD extends EtC { d = this.c[0]; }
t("EventTarget A", () => new EtA());
t("EventTarget B", () => new EtB());
t("EventTarget C", () => new EtC());
t("EventTarget D", () => new EtD());

class DxA extends DOMException { a = (runs++, this.message + this.name); }
class DxB extends DxA { b = [this.a, runs++]; }
class DxC extends DxB { constructor(m: any, n: any) { super(m, n); } c = [this.b.length, runs++]; }
class DxD extends DxC { d = this.c[0]; }
t("DOMException A", () => new DxA("m", "AbortError"));
t("DOMException B", () => new DxB("m", "AbortError"));
t("DOMException C", () => new DxC("m", "AbortError"));
t("DOMException D", () => new DxD("m", "AbortError"));

class RqA extends Request { a = (runs++, this.url); }
class RqB extends RqA { b = [this.a, runs++]; }
class RqC extends RqB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class RqD extends RqC { d = this.c[0]; }
t("Request A", () => new RqA("http://x.y/"));
t("Request B", () => new RqB("http://x.y/"));
t("Request C", () => new RqC("http://x.y/"));
t("Request D", () => new RqD("http://x.y/"));

class RsA extends Response { a = (runs++, this.status); }
class RsB extends RsA { b = [this.a, runs++]; }
class RsC extends RsB { constructor(b: any, i: any) { super(b, i); } c = [this.b.length, runs++]; }
class RsD extends RsC { d = this.c[0]; }
t("Response A", () => new RsA("b", { status: 201 }));
t("Response B", () => new RsB("b", { status: 201 }));
t("Response C", () => new RsC("b", { status: 201 }));
t("Response D", () => new RsD("b", { status: 201 }));

class LsA extends AsyncLocalStorage<any> { a = (runs++, this.run(4, () => this.getStore())); }
class LsB extends LsA { b = [this.a, runs++]; }
class LsC extends LsB { constructor() { super(); } c = [this.b.length, runs++]; }
class LsD extends LsC { d = this.c[0]; }
t("AsyncLocalStorage A", () => new LsA());
t("AsyncLocalStorage B", () => new LsB());
t("AsyncLocalStorage C", () => new LsC());
t("AsyncLocalStorage D", () => new LsD());

class RcA extends AsyncResource { a = (runs++, this.asyncId() > 0); }
class RcB extends RcA { b = [this.a, runs++]; }
class RcC extends RcB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class RcD extends RcC { d = this.c[0]; }
t("AsyncResource A", () => new RcA("R"));
t("AsyncResource B", () => new RcB("R"));
t("AsyncResource C", () => new RcC("R"));
t("AsyncResource D", () => new RcD("R"));

class ErA extends EventEmitterAsyncResource { a = (runs++, this.asyncId > 0); }
class ErB extends ErA { b = [this.a, runs++]; }
class ErC extends ErB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class ErD extends ErC { d = this.c[0]; }
t("EventEmitterAsyncResource A", () => new ErA({ name: "Q" }));
t("EventEmitterAsyncResource B", () => new ErB({ name: "Q" }));
t("EventEmitterAsyncResource C", () => new ErC({ name: "Q" }));
t("EventEmitterAsyncResource D", () => new ErD({ name: "Q" }));

class RdA extends Readable { a = (runs++, this.readableHighWaterMark); }
class RdB extends RdA { b = [this.a, runs++]; }
class RdC extends RdB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class RdD extends RdC { d = this.c[0]; }
t("Readable A", () => new RdA({ highWaterMark: 11 }));
t("Readable B", () => new RdB({ highWaterMark: 11 }));
t("Readable C", () => new RdC({ highWaterMark: 11 }));
t("Readable D", () => new RdD({ highWaterMark: 11 }));

class WrA extends Writable { a = (runs++, this.writableHighWaterMark); }
class WrB extends WrA { b = [this.a, runs++]; }
class WrC extends WrB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class WrD extends WrC { d = this.c[0]; }
t("Writable A", () => new WrA({ highWaterMark: 11 }));
t("Writable B", () => new WrB({ highWaterMark: 11 }));
t("Writable C", () => new WrC({ highWaterMark: 11 }));
t("Writable D", () => new WrD({ highWaterMark: 11 }));

class DuA extends Duplex { a = (runs++, this.readableHighWaterMark); }
class DuB extends DuA { b = [this.a, runs++]; }
class DuC extends DuB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class DuD extends DuC { d = this.c[0]; }
t("Duplex A", () => new DuA({ highWaterMark: 11 }));
t("Duplex B", () => new DuB({ highWaterMark: 11 }));
t("Duplex C", () => new DuC({ highWaterMark: 11 }));
t("Duplex D", () => new DuD({ highWaterMark: 11 }));

class TrA extends Transform { a = (runs++, this.writableHighWaterMark); }
class TrB extends TrA { b = [this.a, runs++]; }
class TrC extends TrB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class TrD extends TrC { d = this.c[0]; }
t("Transform A", () => new TrA({ highWaterMark: 11 }));
t("Transform B", () => new TrB({ highWaterMark: 11 }));
t("Transform C", () => new TrC({ highWaterMark: 11 }));
t("Transform D", () => new TrD({ highWaterMark: 11 }));

class PtA extends PassThrough { a = (runs++, this.writableHighWaterMark); }
class PtB extends PtA { b = [this.a, runs++]; }
class PtC extends PtB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class PtD extends PtC { d = this.c[0]; }
t("PassThrough A", () => new PtA({ highWaterMark: 11 }));
t("PassThrough B", () => new PtB({ highWaterMark: 11 }));
t("PassThrough C", () => new PtC({ highWaterMark: 11 }));
t("PassThrough D", () => new PtD({ highWaterMark: 11 }));

class HsA extends http.Server { a = (runs++, typeof this.listen + this.listenerCount("request")); }
class HsB extends HsA { b = [this.a, runs++]; }
class HsC extends HsB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class HsD extends HsC { d = this.c[0]; }
t("http.Server A", () => new HsA(() => {}));
t("http.Server B", () => new HsB(() => {}));
t("http.Server C", () => new HsC(() => {}));
t("http.Server D", () => new HsD(() => {}));

class HaA extends http.Agent { a = (runs++, this.maxSockets); }
class HaB extends HaA { b = [this.a, runs++]; }
class HaC extends HaB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class HaD extends HaC { d = this.c[0]; }
t("http.Agent A", () => new HaA({ maxSockets: 3 }));
t("http.Agent B", () => new HaB({ maxSockets: 3 }));
t("http.Agent C", () => new HaC({ maxSockets: 3 }));
t("http.Agent D", () => new HaD({ maxSockets: 3 }));

class ImA extends http.IncomingMessage { a = (runs++, typeof this.headers); }
class ImB extends ImA { b = [this.a, runs++]; }
class ImC extends ImB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class ImD extends ImC { d = this.c[0]; }
t("http.IncomingMessage A", () => new ImA(new net.Socket()));
t("http.IncomingMessage B", () => new ImB(new net.Socket()));
t("http.IncomingMessage C", () => new ImC(new net.Socket()));
t("http.IncomingMessage D", () => new ImD(new net.Socket()));

class SrA extends http.ServerResponse { a = (runs++, this.statusCode); }
class SrB extends SrA { b = [this.a, runs++]; }
class SrC extends SrB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class SrD extends SrC { d = this.c[0]; }
t("http.ServerResponse A", () => new SrA({ method: "GET" }));
t("http.ServerResponse B", () => new SrB({ method: "GET" }));
t("http.ServerResponse C", () => new SrC({ method: "GET" }));
t("http.ServerResponse D", () => new SrD({ method: "GET" }));

class SoA extends net.Socket { a = (runs++, this.listenerCount("x")); }
class SoB extends SoA { b = [this.a, runs++]; }
class SoC extends SoB { constructor(x: any) { super(x); } c = [this.b.length, runs++]; }
class SoD extends SoC { d = this.c[0]; }
t("net.Socket A", () => new SoA({}));
t("net.Socket B", () => new SoB({}));
t("net.Socket C", () => new SoC({}));
t("net.Socket D", () => new SoD({}));

class SvA extends net.Server { a = (runs++, typeof this.listen); }
class SvB extends SvA { b = [this.a, runs++]; }
class SvC extends SvB { constructor() { super(); } c = [this.b.length, runs++]; }
class SvD extends SvC { d = this.c[0]; }
t("net.Server A", () => new SvA());
t("net.Server B", () => new SvB());
t("net.Server C", () => new SvC());
t("net.Server D", () => new SvD());

class WsA extends ReadableStream { a = (runs++, this.locked); }
class WsB extends WsA { b = [this.a, runs++]; }
class WsC extends WsB { constructor() { super(); } c = [this.b.length, runs++]; }
class WsD extends WsC { d = this.c[0]; }
t("ReadableStream A", () => new WsA());
t("ReadableStream B", () => new WsB());
t("ReadableStream C", () => new WsC());
t("ReadableStream D", () => new WsD());
