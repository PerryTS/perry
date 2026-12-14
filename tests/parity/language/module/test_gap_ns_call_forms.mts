import * as Eff from "./fixtures/ns_call/eff.mjs";
import * as low from "./fixtures/ns_call/eff.mjs";
import { Eff as BEff, eff as beff, Deep } from "./fixtures/ns_call/barrel2.mjs";
import * as Cyc from "./fixtures/ns_call/cyc.mjs";
import * as cyc2 from "./fixtures/ns_call/cyc2.mjs";
const p = (l, v) => console.log(l, JSON.stringify(v));
const t = (l, f) => { try { p(l, f()) } catch (e) { console.log(l, "threw", e.constructor.name, e.message) } };
const xs = [1, 2, 3], none = [];
for (const [n, f] of Object.entries({
  Eff: () => [Eff.Union(1, 2), Eff.both(1, 2, 3), Eff.both(), Eff.all(1, 2), Eff.allThis(1, 2), Eff.cntThis(1, 2), Eff.cntThis(), Eff.cntThis0(1), Eff.succeed(1), Eff.viaApply(1, 2), Eff.map(1, (x) => x + 1), Eff.map((x) => x + 1)(4), Eff.alias(1, 2), Eff.cntAlias(1, 2), Eff["str name"](1), Eff.default(1, 2)],
  low: () => [low.Union(1, 2), low.both(1, 2, 3), low.both(), low.all(1, 2), low.allThis(1, 2), low.cntThis(1, 2), low.cntThis(), low.cntThis0(1), low.succeed(1), low.viaApply(1, 2), low.map(1, (x) => x + 1), low.map((x) => x + 1)(4), low.alias(1, 2), low.cntAlias(1, 2), low["str name"](1), low.default(1, 2)],
  BEff: () => [BEff.Union(1, 2), BEff.both(1, 2, 3), BEff.both(), BEff.all(1, 2), BEff.allThis(1, 2), BEff.cntThis(1, 2), BEff.cntThis(), BEff.cntThis0(1), BEff.succeed(1), BEff.viaApply(1, 2), BEff.map(1, (x) => x + 1), BEff.alias(1, 2), BEff.cntAlias(1, 2), BEff.default(1, 2)],
  beff: () => [beff.Union(1, 2), beff.both(1, 2, 3), beff.all(1, 2), beff.allThis(1, 2), beff.cntThis(1, 2), beff.viaApply(1, 2), beff.map(1, (x) => x + 1), beff.default(1, 2)],
  Deep: () => [Deep.Union(1, 2), Deep.both(1, 2, 3), Deep.all(1, 2), Deep.allThis(1, 2), Deep.cntThis(1, 2), Deep.viaApply(1, 2), Deep.default(1, 2)],
  spreadU: () => [Eff.Union(...xs), Eff.Union(0, ...xs, 4), Eff.both(...xs), Eff.all(...xs), Eff.all(0, ...none), Eff.allThis(...xs), Eff.allThis(0, ...xs, 9), Eff.cntThis(...xs), Eff.viaApply(...xs), Eff.map(...[1, (x) => x * 3]), Eff.default(...xs)],
  spreadL: () => [low.Union(...xs), low.both(...xs), low.all(...xs), low.allThis(...xs), low.cntThis(...xs), low.cntThis0(...none), low.viaApply(...xs), low.map(...[1, (x) => x * 3]), beff.allThis(...xs), Deep.cntThis(...xs, ...xs)],
  same: () => [Eff === low, BEff === Eff, beff === low, Deep === Eff, beff === beff],
  klass: () => [new Eff.Box(1, 2), Eff.Box.of(5), new low.Box(1), low.Box.of(5, 6), new BEff.Box(3)],
  boom: () => [Eff.boom(1)],
  boom2: () => Eff.boom(1, 2),
  boom3: () => low.boom(1, 2),
  gen: () => [[...Eff.gThis(1, 2)], [...low.gThis(1, 2, 3)]],
  newT: () => [Eff.newT(), low.newT(), typeof new low.newT()],
  keys: () => [Eff.keys(), low.keys(), beff.keys()],
  six: () => [Eff.six(1, 2, 3, 4, 5, 6, 7, 8), low.six(1), low.six(...xs, ...xs, ...xs)],
  callee: () => [Eff.callee(), low.callee()],
  arrowIn: () => [Eff.arrowIn(1, 2), low.arrowIn()],
  cyc: () => [Cyc.who(1, 2), Cyc.viaSelf(), Cyc.viaOther(), Cyc.early, cyc2.back(), cyc2.who()],
  gc: () => [low.gc({ k: "a" }, 20000, { k: "c" }), Eff.gc({ k: "a" }, 20000, { k: "c" }), low.gc(...[{ k: "a" }, 20000], { k: "c" })],
  throwArg: () => low.cntThis(1, (() => { throw new TypeError("arg") })()),
  nested: () => low.allThis(low.cntThis(1, 2), Eff.allThis(low.cntThis0(), 2)),
  call: () => [low.cntThis.call({ marker: "m" }, 1, 2), low.allThis.apply({ marker: "m" }, xs), low.cntThis.bind({ marker: "b" }, 1)(2, 3)],
})) t(n, f);
let acc = 0; for (let i = 0; i < 20000; i++) acc += low.cntThis0(i, i) + low.cntThis(i)[0] + Eff.all(i)[1]; p("loop", acc);
p("a", [await Eff.aThis(1, 2), await low.aThis(1), await low.aThis(...xs)]);
for await (const v of low.agThis(1, 2)) p("ag", v);
try { low.boom("st", 1) } catch (e) { p("stack", e.stack.split("\n").filter((l) => /^\s+at .*\bboom\b/.test(l)).length) }
try { Eff.boom("st", ...[1]) } catch (e) { p("stack2", e.stack.split("\n").filter((l) => /^\s+at .*\bboom\b/.test(l)).length) }
