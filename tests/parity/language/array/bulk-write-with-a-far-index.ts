// Bulk element writes into long-lived arrays that also hold one far index:
// the elements written must still be there after a lot of later allocation.
const FAR = 5_000_000;
const item = (n: number) => ({ n, name: "item" + n });

function allocate(count: number): number {
  let total = 0;
  for (let i = 0; i < count; i++) {
    const o = { i, text: "t" + i };
    total += o.text.length;
  }
  return total;
}

function lists(far: boolean): any[][] {
  const all: any[][] = [];
  for (let j = 0; j < 20; j++) {
    const a: any[] = [];
    for (let i = 0; i < 1000; i++) a.push(i);
    if (far) a[FAR] = 1;
    all.push(a);
  }
  return all;
}

function wrong(all: any[][], count: number): number {
  let bad = 0;
  for (const [j, a] of all.entries()) {
    for (let i = 0; i < count; i++) {
      const o = a[i];
      if (!o || o.n !== j || o.name !== "item" + j) bad++;
    }
  }
  return bad;
}

for (const far of [false, true]) {
  const filled = lists(far);
  let total = allocate(3_000_000);
  for (const [j, a] of filled.entries()) a.fill(item(j), 0, 100);
  const before = wrong(filled, 100);
  total += allocate(3_000_000);
  console.log(far ? "far index" : "dense", before, wrong(filled, 100), total > 0);
}
