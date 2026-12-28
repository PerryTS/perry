function t(n: string, f: () => any) { let r: any; try { r = f(); } catch (e: any) { r = "throws " + e.name + ": " + e.message; } console.log(n, r); }
const D = (o: any, k: any) => JSON.stringify(Object.getOwnPropertyDescriptor(o, k));
t("sealed msg", () => { const e: any = new Error("a"); Object.seal(e); e.message = "b"; return e.message + D(e, "message"); });
t("pe msg", () => { const e: any = new TypeError("a"); Object.preventExtensions(e); e.message = "b"; e.zz = 1; return e.message + e.zz + D(e, "message"); });
t("frozen msg", () => { const e: any = new Error("a"); Object.freeze(e); try { e.message = "b"; } catch (x: any) { return x.constructor.name; } return e.message; });
t("sealed stack", () => { const e: any = new Error("a"); Object.seal(e); e.stack = "b"; return e.stack; });
t("sealed cause", () => { const e: any = new Error("a", { cause: 1 }); Object.seal(e); e.cause = 2; return e.cause; });
t("sealed nomsg", () => { const e: any = new Error(); Object.seal(e); let r = ""; try { e.message = "b"; } catch (x: any) { r = x.message; } return r + "|" + e.message; });
t("sealed name", () => { const e: any = new Error("q"); e.name = "N"; Object.seal(e); e.name = "M"; return e.name; });
t("sealed key", () => { const e: any = new Error("q"); Object.seal(e); const k = "mess" + "age"; e[k] = "z"; Reflect.set(e, "message", e.message + "y"); return e.message; });
t("sealed def", () => { const e: any = new Error("q"); Object.seal(e); Object.defineProperty(e, "message", { value: "w" }); return e.message; });
t("cause and errors", () => { const e: any = new AggregateError([1], "m", { cause: 1 }); Object.seal(e); e.errors = [2]; e.cause = 3; return D(e, "errors") + D(e, "cause"); });
t("strict frozen", () => { "use strict"; const e: any = new Error("a"); Object.freeze(e); try { e.message = "b"; } catch (x: any) { return x.constructor.name + e.message; } return "stored"; });
t("strict no own message", () => { "use strict"; const e: any = new Error(); Object.preventExtensions(e); e.message = "b"; return "stored"; });
t("subclass", () => { class E2 extends Error {} const e: any = new E2("a"); Object.seal(e); e.message = "b"; return e.message + String(e); });
t("read-only", () => { const e: any = new Error("a"); Object.defineProperty(e, "message", { writable: false }); Object.seal(e); try { e.message = "b"; } catch (x: any) { return x.constructor.name + e.message; } return e.message; });
for (const lock of [Object.seal, Object.freeze, Object.preventExtensions, (x: any) => x])
  for (const key of ["message", "cause"])
    t("read-only then locked " + key, () => {
      const e: any = new Error("a", { cause: 1 });
      Object.defineProperty(e, key, { writable: false });
      lock(e);
      try { e[key] = "b"; } catch {}
      return D(e, key) + e[key];
    });
// The first write to the slot is the one of Reflect.set.
for (const lock of [Object.seal, Object.preventExtensions, Object.freeze, (x: any) => x])
  for (const key of ["message", "cause", "errors"])
    t("Reflect.set writes first " + key, () => {
      const e: any = new AggregateError([1], "first", { cause: 1 });
      lock(e);
      const heir: any = Object.create(e);
      return [Reflect.set(heir, key, "heir"), Reflect.set(e, key, "second"), Reflect.set(e, "added", 1)].join() + JSON.stringify([e[key], heir[key]]);
    });
