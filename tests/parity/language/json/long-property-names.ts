// JSON.parse keeps no property name of more than 1 KB for the next document,
// so equal long names are different strings that act as one name.
const long = (tag: string): string => tag + "_" + "n".repeat(5000);
const show = (o: any): string =>
  Object.keys(o).map((k) => k.slice(0, 6) + ":" + k.length + "=" + JSON.stringify(o[k]).slice(0, 40)).join(" ");

const a = long("a"), b = long("b");

// A long name, then a short one, then the same names again.
for (let i = 0; i < 3; i++) {
  console.log(show(JSON.parse(`{"${a}":${i}}`)), show(JSON.parse(`{"id":${i}}`)));
  console.log(show(JSON.parse(`{"${a}":${i},"id":${i},"${b}":[${i}]}`)));
}

// A repeated name replaces its value: few, more than eight and many fields.
for (const n of [0, 1, 6, 7, 12, 127, 128, 200]) {
  const between = Array.from({ length: n }, (_, i) => `"s${i}":${i},`).join("");
  const o = JSON.parse(`{"${a}":1,${between}"${a}":2,"id":3,"${a}":4}`);
  console.log(n, Object.keys(o).length, o[a], o.id, Object.keys(o)[0] === a);
}

// Escaped and plain spellings are one name.
const spelled = JSON.parse(`{"${a}":1,"\\u0061${a.slice(1)}":2}`);
console.log(Object.keys(spelled).length, spelled[a]);

// Records of one shape, and one that departs from it.
const rows = JSON.parse(`[{"${a}":1,"id":1},{"${a}":2,"id":2},{"${a}":3,"${b}":3,"${a}":4},{"id":5,"${a}":5}]`);
console.log(rows.map(show).join("\n"));

// A large array that is read element by element, then as a whole.
const items = JSON.parse("[" + Array.from({ length: 60 }, (_, i) => `{"${long("k" + (i % 7))}":${i},"id":${i},"id":${i + 1}}`).join(",") + "]");
console.log(show(items[3]), show(items[50]), items[3].id, items[50][long("k1")]);
console.log(items.map((o: any) => o.id).join(), JSON.stringify(items).length);

// A reviver sees each name once, and the source text.
const seen: string[] = [];
const revived = JSON.parse(`{"${a}":1.50,"in":{"${b}":2,"${a}":[3]}}`, function (this: any, k: string, v: any, c?: any) {
  seen.push(k.slice(0, 3) + k.length + ":" + (c && c.source));
  return typeof v === "number" ? v * 2 : v;
});
console.log(seen.join(" "), JSON.stringify(revived).length, revived[a], revived.in[b], revived.in[a][0]);
