// parity-gc: stress
// perry-test: run-timeout=90
// Arrays that outgrow their storage again and again while they hold elements
// younger than themselves: only objects, only strings, a mixture with numbers
// and holes. The larger copy has to go on holding every young element, and the
// pushes after a growth land beside elements that moved with it.
type Item = { n: number; s: string };
const items: Item[] = [];
const names: string[] = [];
const mixed: (Item | string | number | undefined)[] = [];
const late: Item[] = [];
for (let i = 0; i < 500; i++) late.push({ n: i, s: 'l' + i });

for (let i = 0; i < 11000; i++) {
  items.push({ n: i, s: 'i' + i });
  names.push('name ' + i);
  if (i % 5 === 4) mixed.length++;
  else if (i % 5 === 3) mixed.push(i);
  else if (i % 5 === 2) mixed.push('m' + i);
  else mixed.push({ n: i, s: 'x' + i });
  // An old element makes way for a young one before the next growth.
  if (i % 7 === 0) late[(i / 7) % 500] = { n: i, s: 'w' + i };
}
for (let i = 0; i < 1000; i++) late.push({ n: i, s: 'p' + i });

let wrong = 0;
for (let i = 0; i < 11000; i++) {
  if (items[i].n !== i || items[i].s !== 'i' + i) wrong++;
  if (names[i] !== 'name ' + i) wrong++;
  const m = mixed[i];
  const k = i % 5;
  if (k === 4 ? i in mixed : k === 3 ? m !== i : k === 2 ? m !== 'm' + i : (m as Item).s !== 'x' + i) wrong++;
}
console.log('elements', items.length, names.length, mixed.length, 'wrong', wrong);
let replaced = 0;
let kept = 0;
let added = 0;
for (const item of late) {
  if (item.s === 'w' + item.n) replaced++;
  else if (item.s === 'l' + item.n) kept++;
  else if (item.s === 'p' + item.n) added++;
}
console.log('late', late.length, replaced, kept, added);
export {};
