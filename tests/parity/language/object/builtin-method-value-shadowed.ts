// A member read asks the receiver's own properties first, then its actual prototype. A name that is a method of the
// receiver's builtin kind says nothing about the value, so `typeof o.m` is the type of whatever the read gives.
import { AsyncResource, createHook } from "node:async_hooks";
import fs from "node:fs";
import crypto from "node:crypto";
import buffer from "node:buffer";
import { PerformanceObserver } from "node:perf_hooks";
import { PassThrough, Readable, Writable } from "node:stream";

const K = (x: string): string => JSON.parse(JSON.stringify([x]))[0];
const sh = (v: any): string => (typeof v === "function" ? "fn" : String(v));
const show = (t: string, ...v: any[]): void => console.log(t + ":", v.map(sh).join(" "));

// ---- Set, each way to shadow, each way to read
{ const s: any = new Set([1]); show("Set plain", typeof s.has, typeof s["add"], s.has === Set.prototype.has, typeof s.has === "function"); }
{ const s: any = new Set([1]); s.has = 1; show("Set store", typeof s.has, typeof s["has"], typeof s[K("has")], typeof s?.has, s.has, typeof s.has === "function", typeof s.add); }
{ const s: any = new Set([1]); s[K("has")] = 1; show("Set run-time key", typeof s.has, s.has, Object.keys(s).join()); }
{ const s: any = new Set([1]); Object.assign(s, JSON.parse('{"add":1,"foo":2}')); show("Set assign", typeof s.add, s.add, s.foo); }
{ const s: any = new Set([1]); Object.defineProperty(s, "has", { value: "x" }); show("Set define", typeof s.has, s.has); }
{ const s: any = new Set([1]); let n = 0; Object.defineProperty(s, "has", { get() { n++; return 8; } }); show("Set accessor", typeof s.has, n); }
{ const s: any = new Set([1]); Object.defineProperty(s, "has", { value: undefined }); show("Set undefined", typeof s.has, "has" in s, typeof s.has === "undefined"); }
{ const s: any = new Set([1]); s.has = 1; delete s.has; show("Set deleted", typeof s.has); }
{ const s: any = new Set([1]); Object.setPrototypeOf(s, { has: 1 }); show("Set prototype", typeof s.has, typeof s.add); }
{ const s: any = new Set([1]); Object.setPrototypeOf(s, null); show("Set null prototype", typeof s.has); }
{ const s: any = new Set([1]); s.has = 1; let r; try { r = s.has(1); } catch (e) { r = (e as Error).name; } show("Set call", r); }
{ const s = new Set<number>(); (s as any).forEach = null; show("Set typed", typeof s.forEach, s.forEach); }
class Sub extends Set<number> { get has(): any { return 6; } }
{ const s = new Sub(); show("Set subclass", typeof s.has, typeof s.add); }

// ---- Map
{ const m = new Map<string, number>(); show("Map plain", typeof m.get, typeof m.set); (m as any).get = 5; show("Map typed", typeof m.get, m.get); }
{ const m: any = new Map(); m.set = 5; show("Map any", typeof m.set, m.set); }

// ---- a declared field type is not the field's value
class Holder { s: Set<number>; m: Map<number, number>; constructor(s: any, m: any) { this.s = s; this.m = m; } t(): string { return typeof this.s.has + " " + typeof this.m.get; } }
show("field", new Holder({ has: 1 }, { get: "x" }).t(), new Holder(new Set(), new Map()).t());

// ---- streams
const own = (t: string, o: any): void => { show(t + " parameter", typeof o.on); };
{ const r = new Readable({ read() {} }); show("Readable plain", typeof r.on, typeof r.emit); (r as any).on = 7; show("Readable", typeof r.on, r.on, typeof r.once); own("Readable", r); }
{ const w = new Writable({ write(_a, _b, c) { c(); } }); (w as any).off = undefined; show("Writable", typeof w.off, w.off); }
{ const p = new PassThrough(); Object.defineProperty(p, "emit", { value: "e" }); show("PassThrough", typeof p.emit, p.emit); }
const declared = (r: Readable): string => typeof r.on;
show("declared stream", declared({ on: 1 } as any));

// ---- Headers
{ const h = new Headers(); show("Headers plain", typeof h.get, typeof h.append); (h as any).get = 1; show("Headers", typeof h.get, h.get); }
{ const r = new Response("x"); show("Response.headers", typeof r.headers.get, typeof r.headers.keys); }

// ---- a native module's default export is an ordinary object
(fs as any).statSync = 2; show("fs", typeof fs.statSync, fs.statSync, typeof fs.readFile);
Object.defineProperty(crypto, "randomBytes", { value: 3, configurable: true }); show("crypto", typeof crypto.randomBytes, crypto.randomBytes);
show("buffer", typeof (buffer as any).alloc, typeof buffer.Buffer);
{ const c = process.cwd; (process as any).cwd = 4; show("process", typeof process.cwd, process.cwd); process.cwd = c; show("process back", typeof process.cwd); }
{ const f = process.allowedNodeEnvironmentFlags; show("flags", typeof f.has, typeof process.allowedNodeEnvironmentFlags.has, typeof f.size); }

// ---- names HIR used to answer for `typeof` by receiver kind
{ const e = new TextEncoder(), d = new TextDecoder(); show("text codecs plain", typeof e.encode, typeof e.encodeInto, typeof d.decode); (e as any).encode = 7; (d as any).decode = "d"; show("text codecs", typeof e.encode, e.encode, typeof d.decode, d.decode); }
{ const h = createHook({ init() {} }); show("AsyncHook plain", typeof h.enable, typeof h.disable); (h as any).enable = 7; show("AsyncHook", typeof h.enable); }
{ const r = new AsyncResource("X"); show("AsyncResource plain", typeof r.asyncId, typeof r.bind); (r as any).bind = 7; show("AsyncResource", typeof r.bind); }
{ const o = new PerformanceObserver(() => {}); show("PerformanceObserver plain", typeof o.observe, typeof o.takeRecords); (o as any).observe = 7; show("PerformanceObserver", typeof o.observe); }
{ show("process hooks plain", typeof process.dlopen, typeof process.ref, typeof process.getBuiltinModule, typeof process.sourceMapsEnabled); (process as any).dlopen = 7; show("process hooks", typeof process.dlopen); }
