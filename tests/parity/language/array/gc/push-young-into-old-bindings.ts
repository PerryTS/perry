// parity-env: PERRY_GC_SCHEDULE_SEED=41
// Fresh objects and strings pushed into arrays that outlive many collections.
// The arrays are old by then and only they hold the new elements, so each push
// has to record the element for the next collection of the young generation.
// The arrays are held by a module variable, by a captured variable and by a
// module variable that the argument may replace.
type Entry = { n: number; s: string };
const held: Entry[] = [];
const names: string[] = [];
let replaced: Entry[] = [];
let earlier: Entry[] = [];

function makeCaptured(): { add: (n: number) => number; list: () => Entry[] } {
  let list: Entry[] = [];
  return {
    add: (n) => { if (n < 0) list = []; return list.push({ n, s: 'c' + n }); },
    list: () => list,
  };
}
const captured = makeCaptured();

function entry(n: number): Entry {
  if (n === 1500) {
    earlier = replaced;
    replaced = [];
  }
  return { n, s: 'r' + n };
}

function check(name: string, list: Entry[], letter: string, first: number): void {
  let wrong = 0;
  for (let i = 0; i < list.length; i++) {
    if (list[i].n !== first + i || list[i].s !== letter + (first + i)) wrong++;
  }
  console.log(name, list.length, 'wrong', wrong);
}

for (let i = 0; i < 3000; i++) {
  held.push({ n: i, s: 'h' + i });
  names.push('name ' + i);
  captured.add(i);
  replaced.push(entry(i));
}
check('module', held, 'h', 0);
check('captured', captured.list(), 'c', 0);
check('before the argument replaced it', earlier, 'r', 0);
check('after', replaced, 'r', 1501);
console.log('strings', names.length, names.every((s, i) => s === 'name ' + i));
export {};
