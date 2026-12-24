// A member of a native namespace is one function value: its identity is stable
// and a call of the value runs that function, whatever the namespace holds by
// the time of the call.
import path from "node:path";
import os from "node:os";
import { originals, readAgain } from "./fixtures/native-member-value-other.ts";

const P: any = process;
const B: any = Buffer;
// Printed at the end: node's own output code calls Buffer.from.
const lines: [string, unknown][] = [];
const show = (label: string, value: unknown) => { lines.push([label, value]); };

show("identity", [B.from === B.from, P.cwd === P.cwd, path.join === path.join, os.platform === os.platform]);
show("two modules", [originals.from === B.from, originals.cwd === P.cwd, originals.join === path.join]);

// Kept before the member is replaced.
const { from, isBuffer } = B;
const cwd = P.cwd;
const uptime = P.uptime;
const join = path.join;
const real = P.cwd();
show("destructured", [from("ab").toString(), isBuffer(from("x")), join("a", "..", "b")]);

B.from = (x: string) => "from:" + x;
P.cwd = () => "patched";
(path as any).join = (...parts: string[]) => "join:" + parts.length;
show("replaced", [B.from("q"), P.cwd(), path.join("a", "b"), readAgain()]);
show("kept", [from("ab").toString(), cwd() === real, join("a", "b")]);

// A replacement that calls the value it replaced.
P.cwd = () => "[" + (cwd() === real) + "]";
show("wrapped", [P.cwd(), P.cwd()]);

B.from = from;
P.cwd = cwd;
(path as any).join = join;
show("restored", [B.from === from, P.cwd() === real, path.join("a", "b"), readAgain()[2]]);

// Before its first use.
P.hrtime = () => "hr";
show("first use", P.hrtime());

delete P.uptime;
show("deleted", [P.uptime, "uptime" in P, typeof uptime()]);

Object.defineProperty(P, "memoryUsage", { value: () => 7, configurable: true, writable: true });
show("defined", P.memoryUsage());
Object.defineProperty(B, "isBuffer", { get: () => () => "got", configurable: true });
show("getter", [B.isBuffer(1), isBuffer(1)]);

show("shape", [from.name, join.name]);
const ticks: string[] = [];
const tick = P.nextTick;
tick(() => ticks.push("none"));
tick((a: number, b: number) => ticks.push(a + "," + b), 1, 2);
setTimeout(() => {
  show("ticks", ticks);
  for (const [label, value] of lines) console.log(label, value);
}, 0);

// Called on a value, by a name known only at run time.
const call = (target: any, name: string, ...args: any[]) => target[name](...args);
show("on a value", [call(P, "cwd") === real, call(path, "basename", "/a/b.c", ".c"), call(B, "byteLength", "abc", "utf8", 9, 9)]);
P.extra = 1;
show("after another store", [call(P, "cwd") === real, call(P, "pid".length === 3 ? "cwd" : "x") === real]);
P.cwd = function (this: any) { return this === P; };
show("replaced on a value", call(P, "cwd"));
delete P.cwd;
try { call(P, "cwd"); } catch (e) { show("deleted on a value", (e as Error).constructor.name); }
P.cwd = cwd;
show("added again", [call(P, "cwd") === real, P.cwd === cwd]);
let reads = 0;
Object.defineProperty(path, "extname", { get() { reads++; return (s: string) => "ext:" + s; }, configurable: true });
show("accessor on a value", [call(path, "extname", "a.b"), reads]);
path.dirname("/a/b");
const twice = path.dirname.bind(null, "/x/y").bind(null, "ignored");
show("bound twice", [twice(), path.dirname.call({}, "/p/q"), Reflect.apply(path.dirname, 7, ["/r/s", 1])]);
const heir = Object.create(P);
show("inherited", [heir.cwd() === real, Object.getPrototypeOf(path) === Object.prototype, "toString" in (os as any)]);
show("names", [isBuffer.name, os.platform.name, os.platform.length]);
// Statics of a constructor reached as a value: own, inherited, replaced, behind a getter.
const C: any = { U: Uint8Array, B: Buffer, D: Float64Array };
show("statics", [C.U.of(1, 2).length, C.D.from([1.5]).constructor === Float64Array, C.B.concat([C.B.from("a"), C.B.from("b")]).toString()]);
function Base(this: any) {}
function Heir(this: any) {}
(Base as any).concat = function (this: any, x: number) { return [this === Heir, x]; };
Object.setPrototypeOf(Heir, Base);
C.H = Heir;
show("inherited static", C.H.concat(4));
Object.defineProperty(Heir, "concat", { get(this: any) { return () => ["getter", this === Heir]; }, configurable: true });
show("getter static", C.H.concat(4));
delete (Heir as any).concat;
Object.setPrototypeOf(Heir, null);
try { C.H.concat(4); } catch (e) { show("no static", (e as Error).constructor.name); }
// An own value that is no function hides the parent's; a later store and a delete are seen.
const tried = (f: () => unknown) => { try { return f(); } catch (e) { return (e as Error).constructor.name; } };
Object.setPrototypeOf(Heir, Base);
const own: unknown[] = [];
for (const value of [undefined, null, 5]) { (Heir as any).concat = value; own.push(tried(() => C.H.concat(4))); }
delete (Heir as any).concat;
(Base as any).concat = () => "late";
show("hidden", [...own, tried(() => C.H.concat(4))]);
Object.defineProperty(Base, "name", { value: () => "parent", configurable: true });
show("own name", [tried(() => C.H.name()), tried(() => C.H.length())]);
class Bytes extends Uint8Array {}
C.S = Bytes;
const of = C.U.of;
show("subclass", [C.S.of(1, 2) instanceof Bytes, C.S.from([1]).constructor === Bytes, tried(() => of(1)), of.call(Uint16Array, 65537)[0], of.bind(Float32Array, 1.5)()[0]]);
const concat = C.B.concat;
C.B.concat = function (this: any, ...a: any[]) { return [this === Buffer, a.length]; };
const mine = C.B.concat(1, 2, 3);
delete C.B.concat;
const gone = tried(() => C.B.concat([]));
C.B.concat = concat;
show("static replaced", [mine, gone, C.B.concat([C.B.from("q")]).toString()]);
