// The strict half of arguments-by-value.cts, across modules.
import { exported, exportedThis, pick } from "./fixtures/arguments_by_value/lib.mjs";
import * as lib from "./fixtures/arguments_by_value/lib.mjs";

function written(a: any, b?: any) { a = "new"; b = "newer"; return [a, b, arguments[0], arguments[1], arguments.length]; }
console.log((written as any)("old"), (written as any)("old", "older", 3), (written as any)());
function second(this: any) { return [this, arguments[1]]; }
console.log((second as any)(1), (second as any)(1, 2), second.call(5 as any, ...([1, 2] as [])));

const x: any = exported, t: any = exportedThis, l: any = lib;
console.log(x(1), x(1, 2, 3), l.exported(), l.exported({ a: 1 }, [2]), [4].map(x), x(...[5, 6]));
console.log(t(1), l.exportedThis(1, 2)[0] === lib, l.exportedThis(1, 2).slice(1), t.call("s", 3), t.apply({ q: 1 }, [4, 5]));
console.log(pick({ a: 1 }, "a"), pick({ a: 1 }), pick());
async function later() { await null; return [arguments[0], arguments.length]; }
function* gen() { yield arguments[0]; yield arguments.length; }
console.log(await (later as any)(1, 2), [...(gen as any)(3, 4)]);
