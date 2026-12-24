// R-IMPORT-CONST: an imported literal `const` is that literal in the importer.
// Every place a key can stand, with a key that came through an import.
import {
  ARGS, CONT, JOINED as joined, ZERO, PROTO, LIMIT, FLAG, LENGTH,
} from "./fixtures/import_const/keys.ts";

const show = (label: string, v: unknown) => console.log(label, JSON.stringify(v));

class Node1 {
  [k: string]: any;
  static [joined] = "static field";
  [CONT](x: number): number { return x + LIMIT; }
  get [joined](): string { return "got " + ARGS; }
  constructor(self: unknown, cont: unknown, payload: unknown) {
    this[ARGS] = self;
    this["own" + CONT] = cont;
    this.payload = payload;
  }
  read(): unknown { return this[ARGS]; }
  call(): number { return this[CONT](1); }
}
for (let i = 0; i < 3; i++) {
  const n = new Node1(i, "c", "p");
  show("class", [n.read(), n.call(), n[joined], (Node1 as any)[joined], Object.keys(n)]);
}

function Old(this: any, v: number) { this[ARGS] = v; this[CONT] = v + 1; this.payload = v + 2; }
const old = new (Old as any)(5);
show("constructor function", [old, old[CONT], old.args, ARGS in old, CONT in old]);

const lit: any = { [ARGS]: 1, [CONT]: 2, plain: 3, [joined]() { return ARGS; }, get [LENGTH]() { return 7; } };
show("literal", [lit, lit[ARGS], lit[joined](), lit[LENGTH], lit?.[CONT]]);
lit[ARGS] = 10;
lit[ARGS] += LIMIT;
lit[ARGS]++;
show("write", [lit.args, delete lit[CONT], CONT in lit, Object.keys(lit)]);
const { [ARGS]: taken, ...rest } = lit;
show("destructure", [taken, Object.keys(rest)]);

const arr: any = ["a", "b"];
arr[ZERO] = "z";
show("index string", [arr[ZERO], ZERO in arr, arr[LENGTH], arr.hasOwnProperty(ZERO), { [ZERO]: 1 }]);

const computed: any = { [PROTO]: { inherited: 1 }, a: 1 };
show("computed __proto__", [Object.keys(computed), computed.inherited, Object.getPrototypeOf(computed) === Object.prototype]);
// A write through a computed "__proto__" key is refused by the
// prototype-pollution guard, so only the read is checked here.
const spelled: any = Object.setPrototypeOf({ a: 1 }, { inherited: 2 });
show("read __proto__", [Object.keys(spelled), spelled.inherited, spelled[PROTO]]);
class P { [PROTO]() { return "method"; } }
show("class __proto__", [Object.getOwnPropertyNames(P.prototype)]);

// values
show("values", [LIMIT + 1, LIMIT > 9, FLAG ? "t" : "f", !FLAG, typeof LIMIT, typeof CONT, CONT.length, `${LIMIT}${FLAG}`]);
let total = 0;
for (let i = 0; i < LIMIT; i++) total += i;
show("loop", total);
switch ("args") { case ARGS: show("switch", "matched"); break; default: show("switch", "missed"); }

// a local that shadows the import, in a parameter, a block and a closure
function shadow(ARGS: string): string { return ARGS; }
{ const LIMIT = "block"; show("shadow", [shadow("parameter"), LIMIT, ((CONT: string) => () => CONT)("closure")()]); }
function defaults(a = ARGS, { b = LIMIT } = {}): unknown { return [a, b]; }
show("defaults", defaults());

// not callable, not constructible, not assignable
const attempt = (f: () => unknown) => { try { return f(); } catch (e) { return (e as Error).name; } };
show("calls", [attempt(() => (ARGS as any)()), attempt(() => new (LIMIT as any)()), attempt(() => (lit as any)[CONT]())]);
show("closure", [1, 2].map((x) => [ARGS, x * LIMIT]));
