// Stores under run-time names into receivers the compiler knows nothing about.
function put(o: any, k: any, v: any): any {
  "use strict";
  return (o[k] = v);
}
const say = (...x: unknown[]) => console.log(...x);
const tell = (work: () => unknown) => {
  try {
    say("ok", work());
  } catch (e) {
    say((e as Error).name);
  }
};

const names = "n,id,productId,low,status,a name with spaces,ä,", list = names.split(",");
const row: any = {};
for (const name of list) say(put(row, name, name.length));
say(JSON.stringify(row), Object.keys(row).length);
for (const name of list) put(row, name, null);
say(JSON.stringify(row));

// Index texts: their order, and the other spellings that are no index.
const mixed: any = {};
for (const k of ["b", "10", "a", "9", "01", "-1", "1.5", "4294967295"]) put(mixed, k, k);
say(Object.keys(mixed).join());

// An array and a view keep their own rules for a text.
const arr: any = [1];
put(arr, "3", "x");
put(arr, "name", "y");
say(arr.length, arr.name, 2 in arr);
const view: any = new Uint8Array(2);
put(view, "1", 300);
put(view, "7", 1);
put(view, "name", "z");
say(view.join(), view.name, "7" in view);

// Receivers that refuse, and one that answers.
tell(() => put(Object.freeze({ a: 1 }), "a", 2));
tell(() => put(Object.freeze({ a: 1 }), "b", 2));
tell(() => put(Object.preventExtensions({ a: 1 } as any), "b", 2));
tell(() => put(Object.defineProperty({}, "a", { value: 1 }), "a", 2));
tell(() => put(null, "a", 2));
tell(() => put(undefined, "a", 2));
tell(() => put(5, "a", 2));
let heard = "";
put({ set late(v: string) { heard += v; } }, ["la", "te"].join(""), "own setter");
put(Object.create({ set late(v: string) { heard += ", inherited setter"; } }), "late", "");
say(heard);
say(put(new Proxy({}, { set: (_, k, v) => { heard = String(k) + v; return true; } }), "px", 1), heard);
const proto: any = {};
put(proto, "__proto__", { far: 1 });
say(proto.far, Object.keys(proto).length);
