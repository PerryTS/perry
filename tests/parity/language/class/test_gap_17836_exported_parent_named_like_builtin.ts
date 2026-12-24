// The file exports its `Readable`, which this module names only by an alias, a
// namespace or not at all: `node:stream`'s stays its own class (#17836).
import { Base, Deep, Readable as Own } from "./fixtures/exported_parents_named_like_builtins.ts";
import * as L from "./fixtures/exported_parents_named_like_builtins.ts";
import { Readable } from "node:stream";
class Native extends Readable { _read() { this.push(null); } }
class Mine extends Own { z = 5; }
class ByName extends L.Readable { q = 1; }
class ByBase extends L.Base { q = 2; }
class Sub extends Deep { s = 3; }
const all: any[] = [new Mine(), new ByName(), new ByBase(), new Sub(), new Base()];
for (const o of all) console.log(o.own(), JSON.stringify(o), o instanceof Readable, o instanceof Own, o instanceof L.Readable);
const n: any = new Native();
console.log(n instanceof Readable, n instanceof (Own as any), typeof n.own, typeof n.push, Object.getPrototypeOf(Native) === Readable);
n.on("end", () => console.log("end")); n.resume();
