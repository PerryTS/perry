// A type that another module imports and exports in value syntax is no export at
// run time. Node refuses the program: the expected output is that after tsc.
import * as top from "./fixtures/reexported_types/top.ts";
import * as mid from "./fixtures/reexported_types/mid.ts";
import * as merged from "./fixtures/reexported_types/merged.ts";
import { Shape, Kay, Cup } from "./fixtures/reexported_types/top.ts";
import Def from "./fixtures/reexported_types/mid.ts";
const s: Shape = { a: 1 }, c: Cup = { a: 2 }, d: Def = { a: 3 };
console.log(Object.keys(top).join(), "|", Object.keys(mid).join(), "|", Object.keys(top.all).join());
console.log("Shape" in top, "default" in mid, s.a + c.a + d.a, new Kay().k);
console.log((top as any).Shape, (top as any).D, (mid as any).default, (top.all as any).default);
console.log(Object.keys(merged).join(), merged.default());
import("./fixtures/reexported_types/top.ts").then((x) => console.log(Object.keys(x).join()));
import("./fixtures/reexported_types/mid.ts").then((x) => console.log(Object.keys(x).join()));
