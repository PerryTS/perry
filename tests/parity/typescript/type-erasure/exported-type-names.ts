// The export of a name that is only a type exports nothing; a name that is a
// type and a value exports the value. Node only strips the types and
// rejects such a module, so tests/parity/expected holds the output of the
// program that tsc builds.
import Shape, { area } from "./fixtures/exported-type-names/interface.ts";
import Size, { one } from "./fixtures/exported-type-names/alias.ts";
import Tag, { type Remote, type Label, made } from "./fixtures/exported-type-names/imported.ts";
import { type Inner, type Pair, type Renamed, pair } from "./fixtures/exported-type-names/named.ts";
import Failure, { type Map as MapType, type Mine, failure } from "./fixtures/exported-type-names/globals.ts";
import Thing, { Kind, make } from "./fixtures/exported-type-names/both.ts";
import Again, { type Shape as Square, type Size as Amount, type Inner as Core, Thing as Built, area as areaOf } from "./fixtures/exported-type-names/barrel.ts";
import * as interfaces from "./fixtures/exported-type-names/interface.ts";
import * as aliases from "./fixtures/exported-type-names/alias.ts";
import * as imported from "./fixtures/exported-type-names/imported.ts";
import * as named from "./fixtures/exported-type-names/named.ts";
import * as globals from "./fixtures/exported-type-names/globals.ts";
import * as both from "./fixtures/exported-type-names/both.ts";

const shape: Shape = { side: 3 };
const size: Size = one;
const remote: Remote = made;
const label: Label = "label";
const tag: Tag = "tag";
const inner: Inner = pair[0];
const renamed: Renamed = pair[1];
const again: Pair = [inner, renamed];
const failed: Failure = failure;
const map: MapType = { k: 6 };
const mine: Mine = { s: 8 };
const kind: Kind = Kind.b;
console.log(area(shape), size, remote.r, label, tag, again.length, inner.n, renamed.n, failed.extra, map.k, mine.s);
console.log(new Thing().n, new Thing() instanceof Thing, kind, make(Kind.a));
const square: Square = { side: 4 };
const amount: Amount = 2;
const core: Core = pair[1];
const reexported: Again = { extra: 9 };
console.log(areaOf(square), amount, core.n, reexported.extra, new Built().n, Built === Thing);
for (const [name, module] of Object.entries({ interfaces, aliases, imported, named, globals, both })) {
  console.log(name, Object.keys(module).sort().join(), "default" in module);
}
console.log(new Error("kept").message, new Map([[1, 2]]).size, new Set([1]).size);
