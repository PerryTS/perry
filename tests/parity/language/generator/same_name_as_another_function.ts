// @ts-nocheck
// A minified bundle uses one letter for a generator in one function and for
// any other function elsewhere. What a call returns is not known by the name.
const generators = {
  sync() { function* d() { yield 1; yield 2; } return [...d()].join(); },
  bound() { const d = function* () { yield 3; }; const o = []; for (const h of d()) o.push(h); return o.join(); },
  closed() { let n = 0; function* d() { try { yield n; } finally { n++; } } for (const h of d()) break; return n; },
  async async() { async function* d() { yield 4; } const o = []; for await (const h of d()) o.push(h); return o.join(); },
};
console.log(generators.sync(), generators.bound(), generators.closed());

const iterables: [string, () => any][] = [
  ["array", () => ["a", "b"]],
  ["string", () => "ab"],
  ["Set", () => new Set(["a", "b"])],
  ["Map", () => new Map([["a", "b"]])],
  ["iterator", () => ["a", "b"].entries()],
  ["own next", () => ({ next: () => { throw new Error("not the iterator"); }, *[Symbol.iterator]() { yield "a"; } })],
];

function spread(d) { return [...d()].join(); }
function from(d) { return Array.from(d()).join(); }
function pattern(d) { const [x] = d(); return String(x); }
function argument(d) { return ((...o) => o.join())(...d()); }
function set(d) { return [...new Set(d())].join(); }
function short(d) { const o = []; for (const h of d()) o.push(h); return o.join(); }
function long(d) {
  const o = [];
  for (const h of d()) {
    o.push(h);
    if (h === 1000) o.push(1000 * 2);
    if (h === 1001) o.push(1001 * 2);
    if (h === 1002) o.push(1002 * 2);
    if (h === 1003) o.push(1003 * 2);
    if (h === 1004) o.push(1004 * 2);
    if (h === 1005) o.push(1005 * 2);
    if (h === 1006) o.push(1006 * 2);
    if (h === 1007) o.push(1007 * 2);
    if (h === 1008) o.push(1008 * 2);
    if (h === 1009) o.push(1009 * 2);
    if (h === 1010) o.push(1010 * 2);
    if (h === 1011) o.push(1011 * 2);
    if (h === 1012) o.push(1012 * 2);
    if (h === 1013) o.push(1013 * 2);
    if (h === 1014) o.push(1014 * 2);
    if (h === 1015) o.push(1015 * 2);
    if (h === 1016) o.push(1016 * 2);
    if (h === 1017) o.push(1017 * 2);
    if (h === 1018) o.push(1018 * 2);
    if (h === 1019) o.push(1019 * 2);
    if (h === 1020) o.push(1020 * 2);
    if (h === 1021) o.push(1021 * 2);
    if (h === 1022) o.push(1022 * 2);
    if (h === 1023) o.push(1023 * 2);
    if (h === 1024) o.push(1024 * 2);
    if (h === 1025) o.push(1025 * 2);
    if (h === 1026) o.push(1026 * 2);
    if (h === 1027) o.push(1027 * 2);
    if (h === 1028) o.push(1028 * 2);
    if (h === 1029) o.push(1029 * 2);
    if (h === 1030) o.push(1030 * 2);
    if (h === 1031) o.push(1031 * 2);
    if (h === 1032) o.push(1032 * 2);
    if (h === 1033) o.push(1033 * 2);
    if (h === 1034) o.push(1034 * 2);
    if (h === 1035) o.push(1035 * 2);
    if (h === 1036) o.push(1036 * 2);
    if (h === 1037) o.push(1037 * 2);
    if (h === 1038) o.push(1038 * 2);
    if (h === 1039) o.push(1039 * 2);
    if (h === 1040) o.push(1040 * 2);
    if (h === 1041) o.push(1041 * 2);
    if (h === 1042) o.push(1042 * 2);
    if (h === 1043) o.push(1043 * 2);
    if (h === 1044) o.push(1044 * 2);
    if (h === 1045) o.push(1045 * 2);
    if (h === 1046) o.push(1046 * 2);
    if (h === 1047) o.push(1047 * 2);
    if (h === 1048) o.push(1048 * 2);
    if (h === 1049) o.push(1049 * 2);
    if (h === 1050) o.push(1050 * 2);
    if (h === 1051) o.push(1051 * 2);
    if (h === 1052) o.push(1052 * 2);
    if (h === 1053) o.push(1053 * 2);
    if (h === 1054) o.push(1054 * 2);
    if (h === 1055) o.push(1055 * 2);
    if (h === 1056) o.push(1056 * 2);
    if (h === 1057) o.push(1057 * 2);
    if (h === 1058) o.push(1058 * 2);
    if (h === 1059) o.push(1059 * 2);
    if (h === 1060) o.push(1060 * 2);
    if (h === 1061) o.push(1061 * 2);
    if (h === 1062) o.push(1062 * 2);
    if (h === 1063) o.push(1063 * 2);
    if (h === 1064) o.push(1064 * 2);
    if (h === 1065) o.push(1065 * 2);
    if (h === 1066) o.push(1066 * 2);
    if (h === 1067) o.push(1067 * 2);
    if (h === 1068) o.push(1068 * 2);
    if (h === 1069) o.push(1069 * 2);
  }
  return o.join();
}
function* delegate(d) { yield* d(); }
for (const [name, make] of iterables) {
  console.log(name, spread(make), from(make), pattern(make), argument(make), set(make), short(make), long(make), [...delegate(make)].join());
}

// The name as a local, a catch parameter, a destructured local and a `var`.
function locals() {
  const o = [];
  { const d = Object.getOwnPropertyNames; for (const h of [...d({ x: 1 })]) o.push(h); }
  try { throw () => ["caught"]; } catch (d) { o.push(...d(), [...d()].length); }
  { const { getOwnPropertyNames: d } = Object; o.push(Array.from(d({ y: 1 })).join()); }
  var d = () => ["first"];
  o.push([...d()][0]);
  d = () => new Set(["second"]);
  o.push([...d()][0]);
  return o.join();
}
console.log(locals());

// A generator declaration that is assigned another function.
function* g() { yield 1; }
console.log([...g()].join());
g = () => [7, 8];
console.log([...g()].join(), Array.from(g()).join());

// A nested generator is not the outer function of its name.
function e() { return ["outer"]; }
function nested() { function* e() { yield "inner"; } return [e().next().value, ...e()].join(); }
console.log(e().join(), nested(), [...e()].join());
function* f() { yield "outer"; }
function nested2() { function* f() { yield "inner"; } return [...f()].join(); }
console.log(nested2(), [...f()].join());

// The nested generator comes first, a function of its name later.
function early() { function* p() { yield "first"; } return [p().next().value, ...p()].join(); }
function early2() { function* p() { yield "second"; } return [...p()].join(); }
function p() { return ["later"]; }
console.log(early(), early2(), p().join());
function early3() { function* q() { yield "inner"; } return [typeof q, ...q()].join(); }
function* q() { yield "inner"; }
console.log(early3(), [...q()].join());

// A block has a generator of its own.
function u() { return ["module"]; }
{ function* u() { yield "block"; } console.log([...u()].join()); }
console.log(u().join());

// A call that returns nothing iterable.
try { (function (d) { return [...d()]; })(() => 5); } catch (error) { console.log(error.name); }

async function main() {
  console.log(await generators.async());
  const all = async (d) => { const o = []; for await (const h of d()) o.push(h); return o.join(); };
  console.log(await all(() => ["a", Promise.resolve("b")]));
  console.log(await all(async function* () { yield "c"; }), await all(function* () { yield Promise.resolve("d"); }));
  async function* k() { yield 1; }
  try { for (const h of k()) console.log(h); } catch (error) { console.log(error.name); }
}
main();
