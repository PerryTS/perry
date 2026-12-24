// The same writes in sloppy code are silent; a setter still runs.
var seen: any[] = [], key: any = Symbol("k");
for (var Base of [String, Number, Boolean, BigInt, Symbol] as any[]) {
  Object.defineProperty(Base.prototype, "sloppy", { configurable: true, set: function (this: any, v: any) { seen.push(typeof this + ":" + v); } });
  Object.defineProperty(Base.prototype, "strict", { configurable: true, set: function (this: any, v: any) { "use strict"; seen.push(typeof this + "!" + v); } });
  Object.defineProperty(Base.prototype, key, { configurable: true, set: function (this: any, v: any) { "use strict"; seen.push(typeof this + "#" + v); } });
  Object.defineProperty(Base.prototype, "getter", { configurable: true, get: function () { return 1; } });
}
function put(base: any, name: any, value: any) { base[name] = value; return base[name]; }
function dot(base: any, value: any) { base.sloppy = value; base.strict = value; base.nothing = value; return base.nothing; }
for (var base of ["x", 1, 0, true, 1n, Symbol("p")] as any[]) {
  put(base, "sloppy", 1); put(base, "strict", 2); put(base, key, 3);
  seen.push(put(base, "none", 4), void put(base, "getter", 5), put(base, 0, 6), dot(base, 7), "|");
}
console.log(seen.map(String).join(" "));
var text: any = "abc";
text[0] = "z"; text.length = 9; text.q = 1;
console.log(text, text.length, text.q);
