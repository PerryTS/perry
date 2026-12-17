// Gap test for #12725: URLSearchParams.prototype owns node's
// `[util.inspect.custom](recurseTimes, ctx)` method, between `toString` and
// `Symbol.toStringTag`: a non-enumerable builtin named
// `[nodejs.util.inspect.custom]` of length 2 that renders the list itself,
// honours `ctx.breakLength` and `ctx.stylize`, and refuses any other receiver.
// util.inspect output for params stays as before.
import * as util from "node:util";
const P: any = URLSearchParams.prototype;
const custom = util.inspect.custom;

console.log("symbols", Reflect.ownKeys(P).filter((k) => typeof k === "symbol").map(String).join(","));
console.log("last keys", Reflect.ownKeys(P).slice(-4).map(String).join(","));
const d: any = Object.getOwnPropertyDescriptor(P, custom);
console.log("descriptor", typeof d.value, d.writable, d.enumerable, d.configurable);
console.log("name", JSON.stringify(d.value.name), "length", d.value.length, "prototype", typeof d.value.prototype);

const p: any = new URLSearchParams("a=1&b=2&a=3");
console.log("inherited", custom in p, Object.hasOwn(p, custom), p[custom] === d.value);
const stylize = (s: string, style: string) => `<${style}:${s}>`;
console.log("call", p[custom](2, { stylize, breakLength: 80 }));
console.log("narrow", JSON.stringify(p[custom](2, { stylize, breakLength: 5 })));
console.log("string breakLength", JSON.stringify(p[custom](2, { breakLength: "5" })));
console.log("colors win", JSON.stringify(p[custom](2, { stylize, colors: true, breakLength: 80 })));
const lines: any = new URLSearchParams({ a: "x".repeat(20) + "\n" + "y".repeat(20) });
for (const breakLength of [30, 44, 45, Infinity]) {
  console.log("long string", breakLength, JSON.stringify(lines[custom](2, { stylize, breakLength })));
}
const live: any = new URLSearchParams("a=1");
const editing = {
  get breakLength() {
    if (!live.has("b")) live.append("b", "2");
    return 80;
  },
  stylize(s: string) {
    live.constructor = { name: "Renamed" };
    return s;
  },
};
console.log("edited by ctx", live[custom](2, editing));
console.log("no breakLength", p[custom](null, {}));
console.log("negative depth", p[custom](-1, { stylize }));
console.log("empty", new URLSearchParams()[custom](2, { breakLength: 80 }));

for (const receiver of [{}, null, undefined, P]) {
  try {
    d.value.call(receiver, 2, { breakLength: 80 });
    console.log("no throw");
  } catch (e: any) {
    console.log("throws", e instanceof TypeError, e.message);
  }
}
for (const args of [[2], [2, null], [-1], [-1, {}]]) {
  try {
    p[custom](...args);
    console.log("no throw");
  } catch (e: any) {
    console.log("bad ctx", e instanceof TypeError, e.message);
  }
}
try {
  new d.value();
} catch (e: any) {
  console.log("construct throws", e instanceof TypeError);
}

console.log(util.inspect(p));
console.log(util.inspect({ nested: p }));
// inspect does not run a prototype object's own hook (it would throw here).
console.log("prototype inspects", typeof util.inspect(P));

// The prototype check reads `constructor`, whose getter can allocate and
// collect: the object and its hook survive it.
let held: any[] = [];
const hooked: any = {
  get constructor() {
    for (let i = 0; i < 20000; i++) held.push({ i });
    held = [];
    return Object;
  },
  [custom]: () => "hook kept",
};
for (let i = 0; i < 20; i++) util.inspect(hooked);
console.log(util.inspect(hooked));
function Plain() {}
Plain.prototype[custom] = () => "hook";
console.log("plain prototype", util.inspect(Plain.prototype) === "hook");
class Method {
  [custom]() {
    return "method hook";
  }
}
console.log("class prototype", util.inspect(Method.prototype) === "method hook", util.inspect(new Method()));
