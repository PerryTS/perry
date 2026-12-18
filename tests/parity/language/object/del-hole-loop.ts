// R-DEL-HOLE: the jpeg-js shape. Components are born with three keys, take
// late keys in several functions, are read in hot loops, lose a birth key in
// a loop over the list (`delete cp[j].k`), and are read again afterwards.
function frame(n: number): any {
  const components: any = {}; const order: number[] = [];
  for (let i = 0; i < n; i++) { components[i + 1] = { h: 1 + (i & 1), v: 1 + (i >> 1), qId: i % 2 }; order.push(i + 1); }
  return { components, order, mcusPerLine: 0 };
}
function prepare(f: any) {
  for (const id in f.components) {
    const c = f.components[id];
    c.blocksPerLine = 8 * c.h; c.blocksPerColumn = 4 * c.v;
    c.blocks = new Int32Array(c.blocksPerLine * c.blocksPerColumn);
  }
}
function scan(f: any, seed: number) {
  let t = 0;
  for (const id of f.order) {
    const c = f.components[id]; c.pred = 0;
    for (let i = 0; i < c.blocks.length; i++) { c.pred += (seed + i * c.h + c.v) & 7; c.blocks[i] = c.pred; t += c.pred; }
  }
  return t;
}
function finish(f: any, tables: number[][]) {
  const cp = f.components;
  for (const j in cp) { cp[j].quantizationTable = tables[cp[j].qId]; delete cp[j].qId; }
}
function output(f: any) {
  let t = 0;
  for (const id of f.order) {
    const c = f.components[id];
    for (let r = 0; r < c.blocksPerColumn; r++)
      for (let k = 0; k < c.blocksPerLine; k++) t += c.blocks[r * c.blocksPerLine + k] * c.quantizationTable[(r + k) & 3] * c.h + c.v;
  }
  return t;
}
const tables = [[1, 2, 3, 4], [5, 6, 7, 8]];
let total = 0;
for (let round = 0; round < 5; round++) {
  const f = frame(3 + (round & 1));
  prepare(f); total += scan(f, round);
  const before = Object.keys(f.components[1]).join(",");
  finish(f, tables);
  total += output(f);
  if (round === 0) console.log(before, "|", Object.keys(f.components[1]).join(","), f.components[2].qId, "qId" in f.components[2], f.components[2].h, f.components[2].pred);
}
console.log(total);
