// Every field initializer of a chain of constructors runs once, whichever of
// the constructors calls the next one in place.
import * as M from "./fixtures/fields_run_once/classes.ts";
import { B, D, E, F, G, H, I, log, t } from "./fixtures/fields_run_once/classes.ts";
import * as R from "./fixtures/fields_run_once/returning.ts";
class Local extends F { l = t("l"); constructor(m: any, r: any) { super(m, r); t("L"); } }
class Local2 extends Local { }
// The names sorted: how often each ran.
const go = (n: string, f: () => any) => { log.length = 0; try { const o = f(); console.log(n, log.slice().sort().join(), JSON.stringify(o), o.p()); } catch (e: any) { console.log(n, e.name, e.message, log.slice().sort().join()); } };
for (let round = 0; round < 3; round++) {
  for (const m of [0, 1]) for (const r of [0, 1]) {
    go("B", () => new B(m)); go("D", () => new D(m, r)); go("E", () => new (E as any)(m, r)); go("F", () => new F(m, r));
    go("G", () => new G(m, r)); go("H", () => new H(m)); go("I", () => new I(m)); go("L", () => new Local(m, r)); go("L2", () => new Local2(m, r));
    for (const K of ["D", "E", "F", "G", "H", "I"]) go("dyn " + K, () => new (M as any)[K](m, r));
  }
}
// A foreign new.target: no constructor of the chain has a proven parent.
for (const K of [F, G, I] as any[]) go("reflect " + K.name, () => Reflect.construct(K, [0, 0], Local));
console.log(new G(0).g());
// The same below a class whose constructors return in many ways.
const show = (n: string, f: () => any) => { try { const o = f(); console.log(n, JSON.stringify(o), o.p?.(), o.q?.()); } catch (e: any) { console.log(n, e.name, e.message); } };
class Below extends R.F { z = 9; }
for (const m of [0, 1, 2, 5, 7, 9]) for (const r of [0, 1, 2, 5]) { show("F", () => new R.F(m, r)); show("Below", () => new Below(m, r)); show("E", () => new (R.E as any)(m, r)); }
for (const k of [1, 3, 6]) show("NoSuper", () => new R.NoSuper(k));
