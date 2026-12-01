// JSON.stringify readers that hold member positions across user code (toJSON,
// replacer, nested getters) while that code deletes a sibling of the walked object.
const out = [];
for (let i = 0; i < 3; i++) {
  // plain walk: a member's toJSON deletes an earlier and a later sibling
  const y = { a: 1, b: { toJSON() { delete y.a; delete y.c; return 'B'; } }, c: 3, d: 4, e: 5 };
  out.push(JSON.stringify(y));
  // plain walk: a nested getter deletes a sibling of its parent, then re-adds it
  const z = { a: 1, b: { get x() { delete z.c; z.c = 33; return 7; } }, c: 3, d: 4 };
  out.push(JSON.stringify(z));
  // function replacer deleting from the holder (this) before and after the visit point
  const r = { a: 1, b: 2, c: 3, d: 4, e: 5 };
  out.push(JSON.stringify(r, function (k, v) { if (k === 'b') { delete this.a; delete this.d; } return v; }));
  const r2 = { a: 1, b: 2, c: 3, d: 4, e: 5 };
  out.push(JSON.stringify(r2, function (k, v) { if (k === 'c') delete this.b; return v; }, 2));
  // array of same-shape records (shape template path): a field's toJSON deletes a later sibling
  const rows = [];
  for (let k = 0; k < 6; k++) rows.push({ a: k, b: k + 1, c: k + 2, d: k + 3, e: k + 4, f: k + 5 });
  rows[3].b = { toJSON() { delete rows[3].d; delete rows[3].a; return 'X'; } };
  rows[4].c = { toJSON() { delete rows[4].e; return 'Y'; } };
  out.push(JSON.stringify(rows));
  // nested record: template on a nested 5+ field object
  const nest = { list: [{ a: 1, b: 2, c: 3, d: 4, e: 5 }, { a: 1, b: 2, c: 3, d: 4, e: 5 }] };
  nest.list[1].a = { toJSON() { delete nest.list[1].b; delete nest.list[1].e; return 'Z'; } };
  out.push(JSON.stringify(nest));
}
console.log(out.join('\n'));
