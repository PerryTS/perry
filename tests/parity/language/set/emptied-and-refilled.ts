// A long-lived Set of strings, emptied with clear() or by deleting every
// element and filled again.
const text = (i: number, most: number) => ("t" + i + "-").repeat(1 + ((i * 7919) % most));
let recent: unknown[] = [];
function churn(count: number) {
  for (let i = 0; i < count; i++) {
    if (i % 1000 === 0) recent = [];
    recent.push({ i, s: "x" + i });
  }
}

function run(empty: (set: Set<string>) => void): string {
  const set = new Set<string>();
  for (let i = 0; i < 41; i++) set.add("first" + i);
  for (let i = 0; i < 2; i++) { (globalThis as any).gc?.(); churn(20000); }
  let sizes = 0;
  let length = 0;
  for (let round = 0; round < 16; round++) {
    const most = round % 2 ? 2000 : 50;
    for (let i = 0; i < 41; i++) {
      set.add(text(round * 41 + i, most));
      if (i % 8 === 7) churn(20000 + 2000 * round);
    }
    sizes += set.size;
    for (const value of set) length += value.length;
    empty(set);
    (globalThis as any).gc?.();
    const others: string[] = [];
    for (let i = 0; i < 20 + 12 * round; i++) others.push(text(i, most));
    churn(50000);
    length += others.length;
  }
  return set.size + " " + sizes + " " + length;
}

console.log("clear", run((set) => set.clear()));
console.log("delete", run((set) => {
  for (const value of [...set]) set.delete(value);
}));
