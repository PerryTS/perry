// An object that a number replaces in a Map entry or in an array element while a
// full collection marks, and that an object the mark has already scanned keeps,
// stays alive.
//
// `m.set(k, 1)` after `m.get(k)` stores into the entry that the read found.
// `a.fill(n)`, and `for (i < a.length) a[i] = n` on a `number[]`, are bulk fills.
// As in numeric-store-loop-while-marking.ts, the holders hang at the end of a
// long chain, the cells are near, and the program works between short timers.
const TRIALS = 2;
const CHAIN = 1600000;
const GROUPS = 72;
const PER = 100;
const ROUNDS = 6;
const WAITS = 12;
const BURST = 2000;

class Item {
  a: number;
  b: number;
  constructor(id: number) { this.a = id; this.b = id * 3 + 1; }
}
class Cell { held: any = null; }
class Link { next: Link | null = null; groups: any[] | null = null; }

const cells: Cell[] = [];
for (let i = 0; i < GROUPS * PER; i++) cells.push(new Cell());
function buildChain(): Link {
  const last = new Link();
  last.groups = [];
  for (let i = 0; i < GROUPS; i++) last.groups.push(null);
  let first = last;
  for (let i = 0; i < CHAIN; i++) {
    const link = new Link();
    link.next = first;
    first = link;
  }
  return first;
}
const chain = buildChain();
function groupsOf(first: Link): any[] {
  let link = first;
  while (link.next !== null) link = link.next;
  return link.groups!;
}
function put(i: number, item: any): void { cells[i].held = item; }

function mapGroup(base: number): Map<number, any> {
  const m = new Map<number, any>();
  for (let k = 0; k < PER; k++) m.set(k, new Item(base + k));
  return m;
}
function take(m: Map<number, any>, k: number): any {
  const item = m.get(k);
  m.set(k, 1);
  return item;
}
function load(a: any, base: number): void {
  for (let k = 0; k < PER; k++) a[k] = new Item(base + k);
}
function unload(a: any, base: number): void {
  for (let k = 0; k < PER; k++) put(base + k, a[k]);
}
function* arrayGroup(base: number): any {
  const a: number[] = [];
  for (let k = 0; k < PER; k++) a.push(k);
  load(a, base);
  yield 0;
  unload(a, base);
  if (base % 300 === 0) a.fill(5);
  else if (base % 200 === 0) for (let i = 0; i < a.length; i++) a[i] = 5;
  else for (let i = 0; i < a.length; i++) a[i] = i;
  yield a[7];
}

let sum = 0;
function burst(round: number): void {
  for (let i = 0; i < BURST; i++) {
    const bytes = new Uint8Array(20000);
    bytes[i] = round + 1;
    sum += bytes[i];
  }
}
let survivors: Item[] = [];
function churn(): void {
  survivors = [];
  for (let i = 0; i < 1600000; i++) {
    const x = new Item(-1 - i);
    if (i % 8 === 0) survivors.push(x);
  }
}
const wait = (ms: number): Promise<void> => new Promise((done) => setTimeout(done, ms));

async function run(name: string, make: (base: number) => any, move: (g: any, base: number) => void): Promise<void> {
  let lost = 0;
  let moved = 0;
  for (let trial = 0; trial < TRIALS; trial++) {
    for (const cell of cells) cell.held = null;
    const groups = groupsOf(chain);
    for (let i = 0; i < GROUPS; i++) groups[i] = make(i * PER);
    churn();
    let next = 0;
    for (let round = 0; round < ROUNDS; round++) {
      burst(round);
      for (let w = 0; w < WAITS; w++) {
        await wait(5);
        move(groupsOf(chain)[next], next * PER);
        next += 1;
      }
    }
    churn();
    for (let i = 0; i < GROUPS * PER; i++) {
      const x = cells[i].held;
      moved++;
      if (x.a !== i || x.b !== i * 3 + 1) lost++;
    }
  }
  console.log(name, 'moved', moved, 'lost', lost);
}
async function main(): Promise<void> {
  await run('map', mapGroup, (m, base) => { for (let k = 0; k < PER; k++) put(base + k, take(m, k)); });
  await run('array', (base) => { const g = arrayGroup(base); g.next(); return g; }, (g) => { sum += g.next().value; });
  console.log(survivors.length, sum);
}
main();
export {};
