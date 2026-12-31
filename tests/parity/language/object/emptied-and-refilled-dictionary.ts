// A long-lived plain object used as a dictionary: names are added, the older
// ones deleted, then the rest.
const text = (i: number, most: number) => ("t" + i + "-").repeat(1 + ((i * 7919) % most));
let recent: unknown[] = [];
function churn(count: number) {
  for (let i = 0; i < count; i++) {
    if (i % 1000 === 0) recent = [];
    recent.push({ i, s: "x" + i });
  }
}

const open: Record<string, string> = {};
for (let i = 0; i < 80; i++) open["first" + i] = "first";
for (let i = 0; i < 2; i++) { (globalThis as any).gc?.(); churn(20000); }
let next = 0;
let length = 0;
for (let round = 0; round < 30; round++) {
  const most = round % 2 ? 2000 : 50;
  for (const name of Object.keys(open)) delete open[name];
  const names: string[] = [];
  for (let i = 0; i < 60; i++) {
    const name = "k" + next++;
    names.push(name);
    open[name] = text(next, most);
    if (i % 20 === 19) churn(20000 + 1000 * round);
  }
  for (let i = 0; i < 40; i++) delete open[names[i]];
  // This name makes room: the 20 that are left move down.
  open["more" + round] = "x";
  for (let i = 40; i < 60; i++) {
    length += open[names[i]].length;
    delete open[names[i]];
  }
  (globalThis as any).gc?.();
  const others: string[] = [];
  for (let i = 0; i < 20 + 6 * round; i++) others.push(text(i, most));
  churn(50000);
  length += others.length + Object.keys(open).length;
}
console.log(Object.keys(open).join(), length);
