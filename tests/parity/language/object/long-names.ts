// Names that the program spells, longer than 64 bytes and shorter, and the same names made at run time: every way of adding a key and every way of reading it.
const late = (s: string): string => Array.from(s).reverse().reverse().join("");
const names: string[] = [
  "short",
  "sixtyFour_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopq",
  "sixtyFive_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqr",
  "C:\\Users\\someone\\a project\\with a long way\\to the file\\that is the only key\\of this cache\\module.cjs",
  "upTo256_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz",
  "past256_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0",
  "long_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz012",
  "ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ",
  "名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 ",
];
const literal = (): any => ({
  "short": "k5",
  "sixtyFour_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopq": "k64",
  "sixtyFive_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqr": "k65",
  "C:\\Users\\someone\\a project\\with a long way\\to the file\\that is the only key\\of this cache\\module.cjs": "path",
  "upTo256_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz": "k256",
  "past256_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0": "k257",
  "long_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz012": "k330",
  "ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ": "latin",
  "名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 ": "wide",
});
const assigned = (): any => { const o: any = {};
  o["short"] = "k5";
  o["sixtyFour_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopq"] = "k64";
  o["sixtyFive_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqr"] = "k65";
  o["C:\\Users\\someone\\a project\\with a long way\\to the file\\that is the only key\\of this cache\\module.cjs"] = "path";
  o["upTo256_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz"] = "k256";
  o["past256_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0"] = "k257";
  o["long_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz012"] = "k330";
  o["ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é "] = "latin";
  o["名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 "] = "wide";
  return o; };
const fixed = (o: any): unknown[] => [
  o["short"],
  o["sixtyFour_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopq"],
  o["sixtyFive_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqr"],
  o["C:\\Users\\someone\\a project\\with a long way\\to the file\\that is the only key\\of this cache\\module.cjs"],
  o["upTo256_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz"],
  o["past256_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0"],
  o["long_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz012"],
  o["ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é "],
  o["名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 "],
];
const fixedIn = (o: any): boolean[] => [
  "short" in o,
  "sixtyFour_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopq" in o,
  "sixtyFive_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqr" in o,
  "C:\\Users\\someone\\a project\\with a long way\\to the file\\that is the only key\\of this cache\\module.cjs" in o,
  "upTo256_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz" in o,
  "past256_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0" in o,
  "long_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz012" in o,
  "ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é " in o,
  "名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 " in o,
];
const only: [string, any][] = [
  ["short", { "short": 1 }],
  ["sixtyFour_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopq", { "sixtyFour_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopq": 1 }],
  ["sixtyFive_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqr", { "sixtyFive_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqr": 1 }],
  ["C:\\Users\\someone\\a project\\with a long way\\to the file\\that is the only key\\of this cache\\module.cjs", { "C:\\Users\\someone\\a project\\with a long way\\to the file\\that is the only key\\of this cache\\module.cjs": 1 }],
  ["upTo256_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz", { "upTo256_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz": 1 }],
  ["past256_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0", { "past256_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0": 1 }],
  ["long_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz012", { "long_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz012": 1 }],
  ["ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ", { "ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ñandú é ": 1 }],
  ["名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 ", { "名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 名前 ключ 😀 ": 1 }],
];
const each = (set: (o: any, n: string) => void): any => { const o: any = {}; for (const n of names) set(o, n); return o; };
const roads: [string, () => any][] = [
  ["literal", literal],
  ["assigned", assigned],
  ["by variable", () => each((o, n) => { o[n] = n.length; })],
  ["by late name", () => each((o, n) => { o[late(n)] = n.length; })],
  ["assign", () => Object.assign({}, literal())],
  ["spread", () => ({ first: 0, ...literal() })],
  ["defineProperty", () => each((o, n) => Object.defineProperty(o, n, { value: n.length, enumerable: true, configurable: true, writable: true }))],
  ["accessor", () => each((o, n) => Object.defineProperty(o, n, { get: () => n.length, enumerable: true, configurable: true }))],
  ["fromEntries", () => Object.fromEntries(names.map((n) => [n, n.length]))],
  ["Reflect.set", () => each((o, n) => Reflect.set(o, n, n.length))],
  ["JSON.parse", () => JSON.parse(JSON.stringify(literal()))],
  ["structuredClone", () => structuredClone(literal())],
  ["groupBy", () => Object.groupBy(names, (n: string) => n)],
  ["inherited", () => Object.create(literal())],
  ["null prototype", () => Object.assign(Object.create(null), literal())],
  ["many", () => { const o: any = {}; for (let i = 0; i < 300; i++) o["k" + i] = i; return Object.assign(o, literal()); }],
  ["after delete", () => { const o = literal(); o.extra = 1; for (const n of names) { const v = o[n]; delete o[late(n)]; o[n] = v; } return o; }],
  ["array", () => Object.assign([1, 2], literal())],
  ["function", () => Object.assign(() => 1, literal())],
  ["Map", () => Object.assign(new Map(), literal())],
  ["Error", () => Object.assign(new Error("e"), literal())],
  ["proxy", () => new Proxy(literal(), {})],
  ["frozen", () => Object.freeze(literal())],
];
const reads = (o: any): string => {
  const listed = new Set<string>(); for (const k in o) listed.add(k);
  return names.map((n, i) => {
    const k = late(n);
    return [o[k] !== undefined, o[n] !== undefined, k in o, Object.hasOwn(o, k), Object.prototype.hasOwnProperty.call(o, k), Reflect.get(o, k) !== undefined, Reflect.has(o, k),
      listed.has(k), Object.getOwnPropertyDescriptor(o, k) !== undefined, fixed(o)[i] !== undefined, fixedIn(o)[i]].map(Number).join("");
  }).join(" ");
};
const churn = (): number => { let n = 0; for (let i = 0; i < 400000; i++) { const t = { a: i, b: "t" + i }; n += t.b.length; } return n; };

// The first read of each name is by the text made at run time.
for (const [n, o] of only) console.log(n.length, o[late(n)], late(n) in o, Object.hasOwn(o, late(n)), Object.keys(o)[0] === late(n));
const kept: [string, any][] = [];
for (const [what, make] of roads) { const o = make(); kept.push([what, o]); console.log(what, reads(o)); }
console.log(churn());
for (const [what, o] of kept) console.log("later", what, reads(o));

// One spelling is one key, whichever road came first.
for (const n of names) {
  const a: any = {}; a[late(n)] = 1; a[n] = 2;
  const b: any = Object.assign({}, literal()); b[late(n)] = "new";
  console.log(Object.keys(a).length, a[late(n)], Object.keys(b).length, b[n], delete b[late(n)], n in b, Object.keys(b).length);
}
const lateFirst = each((o, n) => { o[late(n)] = n.length; });
console.log(fixed(lateFirst).join(), fixedIn(lateFirst).join());
const whole = literal();
console.log(names.map((n) => late(n) + "?").map((n) => [whole[n], n in whole, Object.hasOwn(whole, n)].join()).join(" "));
process.env["PERRY_A_NAME_OF_THE_ENVIRONMENT_THAT_IS_LONGER_THAN_SIXTY_FOUR_BYTES_IN_ALL"] = "set";
console.log(process.env[late("PERRY_A_NAME_OF_THE_ENVIRONMENT_THAT_IS_LONGER_THAN_SIXTY_FOUR_BYTES_IN_ALL")]);
