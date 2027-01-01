// The own properties of a built-in instance are listed after its content.
import { inspect } from "node:util";
class Fields extends Map { z = 1; #hidden = 2; get q() { return this.#hidden; } }
class View extends Uint8Array { z = 1; }
class Day extends Date { z = 1; }
class Pending extends Promise<any> { z = 1; }
console.log(new Fields(), new View(2), new Day(0), new Pending(() => {}));
const m: any = new Map(); m.x = 1; console.log(m, [m]);
const s: any = new Set([1]); s[Symbol("k")] = { a: 1 }; console.log(s);
const d: any = new Date(0); d.x = 1; d.self = d; console.log(d);
const r: any = /a/; r.x = 1; console.log(r, [[[[r]]]]);
const p: any = Promise.resolve(1); p.x = 1; console.log(p, [[[[p]]]]);
const u: any = new Uint8Array(1); u.x = 1; console.log(u, [u]);
const f: any = new Float32Array(2); Object.defineProperty(f, "x", { value: 1 }); f.y = "s"; console.log(f);
const a: any = new ArrayBuffer(1); a.x = 1; console.log(a);
const v: any = new DataView(new ArrayBuffer(4), 1, 2); v.x = 1; console.log(v);
console.log(new DataView(new SharedArrayBuffer(1)));
const e: any = new Map(); e.x = 1; console.log([[[e]]], [[[new Map()]]], [[[new Uint8Array(0)]]]);
console.log(inspect(new Day(0), { showHidden: true }), inspect(/a/, { showHidden: true }));
console.log(inspect(new Fields([["a", 1]]), { colors: true }), inspect(new Day(0), { colors: true }));
