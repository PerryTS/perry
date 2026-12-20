// R-LATE-SLOTS: a literal stored into a dictionary; its other keys are added
// later, in other functions, through for-in, element and parameter bindings.
const frame: any = { components: {} as any, order: [] as number[] };

function birth(id: number, h: number, v: number) {
  frame.components[id] = { h, v, q: id * 10 };
  frame.order.push(id);
}

function prepare() {
  for (const id in frame.components) {
    if (!frame.components.hasOwnProperty(id)) continue;
    const c = frame.components[id];
    c.perLine = c.h * 8;
    c.blocks = [c.h, c.v];
  }
}

function setTables(list: any[]) {
  for (let i = 0; i < list.length; i++) {
    list[i].tableDC = { n: i };
  }
}

function addPred(c: any, d: number) {
  c.pred = (c.pred || 0) + d;
}

function show(c: any) {
  console.log(
    c.h, c.v, c.q, c.perLine, c.blocks, c.tableDC && c.tableDC.n, c.pred,
    Object.keys(c).join(","), JSON.stringify(c),
    "pred" in c, c.hasOwnProperty("blocks"), Object.hasOwn(c, "tableDC"),
  );
  const keys: string[] = [];
  for (const k in c) keys.push(k);
  console.log(keys.join("|"), JSON.stringify({ ...c }), JSON.stringify(Object.assign({}, c)));
}

birth(1, 2, 2);
birth(2, 1, 1);
birth(3, 1, 1);
const all = frame.order.map((id: number) => frame.components[id]);
show(all[0]);
prepare();
show(all[1]);
setTables(all);
for (let r = 0; r < 3; r++) for (const c of all) addPred(c, r + c.h);
for (const c of all) show(c);
let sum = 0;
for (let r = 0; r < 1000; r++) for (const c of all) sum += c.blocks[0] + c.tableDC.n + c.pred;
console.log(sum);
