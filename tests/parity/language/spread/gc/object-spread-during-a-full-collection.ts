// Copies are made while a large old heap is collected in steps. A value that only a copy still
// holds, because its source let go of it, has to survive.
type Node = { id: number; next: Node | null };
const old: Node[] = [];
let chain: Node | null = null;
const grow = (count: number): void => {
  for (let i = 0; i < count; i++) {
    chain = { id: old.length, next: i % 64 === 0 ? null : chain };
    old.push(chain);
  }
};
const KEPT = 512;
const kept: any[] = new Array(KEPT).fill(null);
const holder: any = { value: null, text: "", rest: null };
const sources: any[] = [];
for (let i = 0; i < 64; i++) sources.push({ value: { id: -1 }, text: "", list: [0] });

let wrong = 0, checked = 0;
const check = (copy: any, i: number): void => {
  checked++;
  if (copy.value.id !== i || copy.text !== "text " + i || copy.list[0] !== i || copy.list[1].id !== i || copy.tail.id !== i) wrong++;
};
for (let round = 0; round < 40; round++) {
  grow(20000);
  for (let k = 0; k < 20000; k++) {
    const i = round * 20000 + k, source = sources[k & 63], place = k & (KEPT - 1);
    source.value = { id: i }; source.text = "text " + i; source.list = [i, { id: i }];
    const before = kept[place];
    if (before !== null) check(before, before.at);
    const copy = k % 3 === 0 ? { ...source, at: i, tail: { id: i } } : k % 3 === 1 ? { at: i, ...source, tail: { id: i } } : { ...holder, ...source, at: i, tail: { id: i } };
    source.value = null; source.text = ""; source.list = null;
    kept[place] = copy;
  }
  if (round % 8 === 7) old.length = old.length >> 1;
}
for (const copy of kept) check(copy, copy.at);
let sum = 0; for (const node of old) sum = (sum + node.id + (node.next ? node.next.id : 0)) % 1000003;
console.log("checked", checked, "wrong", wrong, "old", old.length, sum);
