// `Number()` is 0 and `Number(undefined)` is NaN; `String()` is "" and
// `String(undefined)` is "undefined". Both hold when the constructor is a
// value, on every way to call it and with `new`.

const show = (value: any): string =>
  typeof value === "string" ? JSON.stringify(value) : Array.isArray(value) ? `[${value.map((v) => show(v)).join()}]` : String(value);
const none: any[] = [];
const one: any[] = [undefined];
const more: any[] = [undefined, 5];
const other: any[] = ["7", undefined];

function forward(this: any, f: any, ...rest: any[]) {
  return f.apply(this, rest);
}
function viaArguments(..._: any[]) {
  return table[current].apply(null, arguments as any);
}

const table: Record<string, any> = { Number, String };
let current = "";
for (current of ["Number", "String"]) {
  const f = table[current];
  const log = (label: string, value: any) => console.log(current, label, show(value));
  log("variable", [f(), f(undefined), f(undefined, 5), f("7", undefined)]);
  log("member", [table[current](), table[current](undefined)]);
  log("optional", [f?.(), f?.(undefined)]);
  log("call", [f.call(), f.call(null), f.call(null, undefined), f.call(null, "7", 2)]);
  for (const list of [none, one, more, other]) {
    log("apply", [f.apply(null, list), Reflect.apply(f, null, list), f(...list), forward(f, ...list), viaArguments(...list)]);
  }
  log("apply without list", [f.apply(null), f.apply(null, undefined)]);
  log("bind", [f.bind(null)(), f.bind(null)(undefined), f.bind(null, undefined)(), f.bind(null, "7")(undefined)]);
  log("map", ["7", undefined, null, true].map(f));
  log("flatMap", one.flatMap(f));
  log("filter", ["7", undefined, 0, ""].filter(f).length);
  log("find", [undefined, 3].find(f));
  log("Array.from", Array.from(["7", undefined], f));
  log("iterator map", [...one.values().map(f)]);
  log("typed array", Array.from(Float64Array.from([undefined as any, 2], f)));
  const holder: any = {};
  Object.defineProperty(holder, "read", { get: f });
  log("getter", holder.read);
  log("new", [new f(), new f(undefined), new f(...none), new f(...one), new f("7", 2)].map((v) => v.valueOf()));
  log("construct", [Reflect.construct(f, none), Reflect.construct(f, one)].map((v) => v.valueOf()));
  log("new bound", [new (f.bind(null))(), new (f.bind(null, undefined))()].map((v) => v.valueOf()));
  log("length", [f.length, f.name]);
}

class Count extends Number {}
class Text extends String {}
console.log(show([new Count(), new Count(undefined), new Text(), new Text(undefined)].map((v) => v.valueOf())));

const N = Number, S = String;
console.log(show([N(), N(undefined), S(), S(undefined)]));
console.log(show([globalThis.Number(), globalThis.Number(undefined), globalThis.String(), globalThis.String(undefined)]));

// The conversions themselves are the direct call's.
const values: any[] = [null, true, "0x10", " 12 ", "x", -0, 10n, [], [5], {}, { valueOf: () => 3, toString: () => "t" }];
for (const value of values) console.log(Object.is(N.call(null, value), Number(value)), S.call(null, value) === String(value));
console.log(S(Symbol("s")));
try {
  N(Symbol("s") as any);
} catch (e: any) {
  console.log(e.name);
}
Promise.resolve(undefined).then(N as any).then((v) => console.log("then", v));
