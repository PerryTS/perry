// Listener lists and event maps of every form a program can give them.
import { EventEmitter } from "node:events";
const f1 = () => { out.push("1"); }, f2 = () => { out.push("2"); }, f3 = () => { out.push("3"); };
let out: string[] = [];
const t = (name: string, body: (e: any) => any) => { out = []; const e: any = new EventEmitter(); let r: any; try { r = body(e); } catch (x: any) { r = x.constructor.name + (x.code ? " " + x.code : ""); } console.log(name + ":", out.join(""), "|", String(r)); };
class L extends Array { pop() { out.push("P"); return super.pop(); } shift() { out.push("S"); return super.shift(); } push(...a: any[]) { out.push("U"); return super.push(...a); } }
t("array subclass list", (e) => { e._events.x = L.of(f1, f2, f3); e._eventsCount = 1; e.emit("x"); e.off("x", f3); e.off("x", f1); e.on("x", f3); e.emit("x"); return typeof e._events.x; });
t("setPrototypeOf list", (e) => { e.on("x", f1).on("x", f2).on("x", f3); Object.setPrototypeOf(e._events.x, { __proto__: Array.prototype, pop() { out.push("P"); return Array.prototype.pop.call(this); }, shift() { out.push("S"); return Array.prototype.shift.call(this); } }); e.off("x", f3); e.off("x", f1); return typeof e._events.x; });
for (const how of ["freeze", "seal", "preventExtensions"] as const) for (const which of ["last", "first", "middle", how === "freeze" ? "add" : "emit"]) t(how + " " + which, (e) => { e.on("x", f1).on("x", f2).on("x", f3); (Object as any)[how](e._events.x); const l = e._events.x; let r = "ok"; try { if (which === "add") e.on("x", f1); else if (which === "emit") e.emit("x"); else e.off("x", which === "last" ? f3 : which === "first" ? f1 : f2); } catch (x: any) { r = x.constructor.name; } return r + " " + l.length + " " + l.map((f: any) => f === f1 ? 1 : f === f2 ? 2 : f === f3 ? 3 : 0).join("") + " count " + e._eventsCount; });
t("length not writable", (e) => { e.on("x", f1).on("x", f2).on("x", f3); const l = e._events.x; Object.defineProperty(l, "length", { writable: false }); let r = "ok"; try { e.off("x", f3); } catch (x: any) { r = x.constructor.name; } return r + l.length + (2 in l); });
t("hole", (e) => { e._events.x = [f1, , f2]; e._eventsCount = 1; e.off("x", f2); return e._events.x.length; });
t("two emitters share a list", (e) => { const o: any = new EventEmitter(); e.on("x", () => { out.push("a"); o.off("x", f2); o.on("x", f3); }).on("x", f2); o._events.x = e._events.x; o._eventsCount = 1; e.emit("x"); out.push("|"); o.emit("x"); return e._events.x === o._events.x; });
t("own listener on list", (e) => { e.on("x", f1).on("x", f2); e._events.x.listener = f3; e.off("x", f3); return e._eventsCount + " " + typeof e._events.x; });
t("own warned", (e) => { e.on("x", f1).on("x", f2); e._events.x.warned = true; for (let i = 0; i < 12; i++) e.on("x", f1); return e._events.x.length; });
t("list is object", (e) => { e._events.x = { length: 2, 0: f1, 1: f2 }; e._eventsCount = 1; return e.emit("x"); });
t("grow during emit", (e) => { e.on("x", () => { out.push("a"); e._events.x.push(f3); }).on("x", f2); return e.emit("x"); });
t("shrink during emit", (e) => { e.on("x", () => { out.push("a"); e._events.x.length = 1; }).on("x", f2); return e.emit("x"); });
t("many names, remove, order", (e) => { for (let i = 0; i < 40; i++) e.on("n" + i, f1); for (let i = 0; i < 40; i += 2) e.off("n" + i, f1); e.on("n0", f2).on("n1", f2); e.emit("n0"); e.emit("n1"); return e.eventNames().length + " " + e.eventNames().slice(-2) + " " + e._eventsCount; });
t("prototype names", (e) => { for (const n of ["toString", "constructor", "__proto__", "hasOwnProperty", "", "#a", "0", "-1", "é"]) e.on(n, f1), e.on(n, f2); for (const n of ["toString", "constructor", "__proto__", "hasOwnProperty", "", "#a", "0", "-1", "é"]) out.push(String(e.emit(n)) + e.listenerCount(n)); return e.eventNames().map(String).join(); });
t("plain map, prototype names", (e) => { e._events = {}; e._eventsCount = 0; for (const n of ["valueOf", "abc", "toString", "constructor", "", "#a", "-1", "é"]) { try { out.push(String(e.emit(n))); e.on(n, f1); out.push(String(e.listenerCount(n))); } catch (x: any) { out.push(x.constructor.name); } } return e._eventsCount; });
t("symbol", (e) => { const s = Symbol("s"); e.on(s, f1).on(s, f2).prependListener(s, f3); e.emit(s); e.off(s, f2); return e.listenerCount(s); });
t("nested throw", (e) => { let n = 0; e.on("x", () => { out.push("a"); if (n++ < 2) e.emit("x"); else throw new Error("t"); }).on("x", f2); try { e.emit("x"); } catch {} const l = e._events.x; e.on("x", f3); const same = l === e._events.x; e.emit("x"); return same; });
t("remove others", (e) => { e.on("x", () => { out.push("a"); e.removeAllListeners("x"); e.on("x", f3); }).on("x", f2).on("x", f2); e.emit("x"); out.push("|"); e.emit("x"); return e.listenerCount("x"); });
t("once wrapper listener", (e) => { e.once("x", f1); e.once("x", f2); e.on("x", f3); e.off("x", f1); const r = e.rawListeners("x"); e.emit("x"); return r.length + typeof r[0].listener + e.listenerCount("x"); });
t("proxy list", (e) => { e.on("x", f1).on("x", f2).on("x", f3); e._events.x = new Proxy(e._events.x, {}); e.emit("x"); e.off("x", f2); return e.listenerCount("x"); });

// Young listeners join a list that has lived through many collections.
const old: any = new EventEmitter();
old.setMaxListeners(0);
let sum = 0;
const add = (k: number) => { const box = { k }; return () => { sum += box.k; }; };
old.on("x", add(1)).on("x", add(2));
let keep: any[] = [];
const names = new EventEmitter();
for (let i = 0; i < 20000; i++) {
  keep.push({ i, text: "t" + i, list: [i, i + 1] });
  if (keep.length > 4000) keep = [];
  if (i % 100 === 0) {
    const young = add(i);
    old.on("x", young);
    names.on("name" + i, young);
    old.emit("x");
    if (i % 300 === 0) { old.off("x", young); names.off("name" + i, young); }
  }
}
old.emit("x");
for (const n of names.eventNames()) names.emit(n);
console.log("young listeners:", sum, old.listenerCount("x"), names.eventNames().length);
