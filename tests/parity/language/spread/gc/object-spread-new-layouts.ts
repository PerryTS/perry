// Most copies here have a key set that no object had before, the others one that is copied again
// and again, and the old heap grows by large lists meanwhile. The recursion reaches no loop, so a collection can only run where something is
// allocated, the making of the layout of a copy included.
const kept: any[] = [];
let wrong = 0, checked = 0;
const check = (copy: any, id: number): void => {
  checked++;
  const names = Object.keys(copy).join();
  const own = "own" + id, more = "more" + id;
  if (names !== copy.names || copy[own].id !== id || copy[more] !== "more " + id || copy.last.id !== id) wrong++;
};
// The same key sets each time: the copies of `wide` fill a nursery block every few hundred.
const wide: any = {};
for (let i = 0; i < 60; i++) wide["wide" + i] = { at: i };
const again = (id: number): void => {
  const leading: any = { ...wide, id: { id } };
  const after: any = { ...{ id: { id } }, ...wide };
  checked += 2;
  if (leading.id.id !== id || leading.wide0.at !== 0 || leading.wide59.at !== 59) wrong++;
  if (after.id.id !== id || after.wide0.at !== 0 || after.wide59.at !== 59 || Object.keys(after)[0] !== "id") wrong++;
  if (id % 16 === 0) held.push(leading, after);
};
const held: any[] = [];
const copyNew = (id: number, depth: number): number => {
  const list = new Array(20000).fill(id);
  const own = "own" + id, more = "more" + id;
  const source: any = { [own]: { id }, [more]: "more " + id };
  const last = { id };
  const leading: any = { ...source, last, names: own + "," + more + ",last,names" };
  const after: any = { ...{ first: id }, ...source, last, names: "first," + own + "," + more + ",last,names" };
  again(id);
  again(id);
  const deeper = depth === 0 ? 0 : copyNew(id + 1, depth - 1);
  check(leading, id);
  check(after, id);
  if (id % 16 === 0) kept.push(leading, after, list);
  return deeper + list[id % 20000] + after.first;
};
let sum = 0;
for (let round = 0; round < 8; round++) {
  sum += copyNew(round * 400, 399);
  if (round % 3 === 2) { kept.length = kept.length >> 1; held.length = held.length >> 1; }
}
for (let i = 0; i < kept.length; i++) if (!Array.isArray(kept[i])) check(kept[i], kept[i].last.id);
for (const copy of held) {
  let places = 0;
  for (let i = 0; i < 60; i++) places += copy["wide" + i].at;
  if (places !== 1770 || copy.id.id % 16 !== 0) wrong++;
}
console.log("checked", checked, "wrong", wrong, "kept", kept.length, held.length, "sum", sum);
