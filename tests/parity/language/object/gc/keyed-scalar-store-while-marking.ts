// An object stays alive when a scalar written through a run-time key overwrites
// it in an old object while a full collection marks, and an object that is
// already marked keeps it. Two stores do that: a number into an own inline slot
// (`Box`), and a boolean into a property whose value is in the object's overflow
// table (`Bag`).
//
// A full collection marks in steps, so a store that overwrites a reference has
// to log the old value first. The groups hang at the end of a long chain. While
// the mark walks the chain, the cells are already marked and the groups are not,
// so only that log keeps an Item that was copied from a group into a cell. A
// program that is about to wait starts the next full collection early and marks
// while it waits. Each round allocates a burst of buffers and then moves Items
// between short timers. Every group holds both kinds, so both stores run during
// the same marking.
const TRIALS = 4;
const CHAIN = 400000;
const GROUPS = 80;
const PER = 50;
const ROUNDS = 6;
const WAITS = 12;
const BURST = 400;
const KEYS: any = ["a", "v"];

class Item {
  a: number;
  b: number;
  constructor(id: number) { this.a = id; this.b = id * 3 + 1; }
}
class Box {
  a: any = 0;
  v: any = null;
}
type Bag = any;
function makeBag(): Bag {
  const o: any = {};
  for (let i = 0; i < 2; i++) o[KEYS[i]] = null;
  return o;
}
class Group { boxes: Box[] = []; bags: Bag[] = []; }
class Cell { held: Item | null = null; }
class Link { next: Link | null = null; groups: Group[] | null = null; }

const boxCells: Cell[] = [];
const bagCells: Cell[] = [];
function buildChain(): Link {
  const last = new Link();
  last.groups = [];
  for (let i = 0; i < GROUPS; i++) {
    const g = new Group();
    for (let k = 0; k < PER; k++) {
      g.boxes.push(new Box());
      g.bags.push(makeBag());
      boxCells.push(new Cell());
      bagCells.push(new Cell());
    }
    last.groups.push(g);
  }
  let first = last;
  for (let i = 0; i < CHAIN; i++) {
    const link = new Link();
    link.next = first;
    first = link;
  }
  return first;
}
const chain = buildChain();
// No variable keeps the groups: the mark would then reach them early.
function groupsOf(first: Link): Group[] {
  let link = first;
  while (link.next !== null) link = link.next;
  return link.groups!;
}

// Buffers of this size are born old, so the old generation grows by a burst.
let sum = 0;
function burst(round: number): void {
  for (let i = 0; i < BURST; i++) {
    const bytes = new Uint8Array(20000);
    bytes[i] = round + 1;
    sum += bytes[i];
  }
}
// Ages what is alive into the old generation. The Items that survive one by
// one are copied into the places a sweep has freed.
let survivors: Item[] = [];
function churn(): void {
  survivors = [];
  for (let i = 0; i < 1600000; i++) {
    const x = new Item(-1 - i);
    if (i % 8 === 0) survivors.push(x);
  }
}
const wait = (ms: number): Promise<void> => new Promise((done) => setTimeout(done, ms));

function fill(): void {
  const groups = groupsOf(chain);
  for (let i = 0; i < GROUPS; i++) {
    for (let k = 0; k < PER; k++) {
      const id = i * PER + k;
      boxCells[id].held = null;
      bagCells[id].held = null;
      groups[i].boxes[k].v = new Item(id);
      groups[i].bags[k][KEYS[1]] = new Item(id);
    }
  }
}
function copyBox(from: Box, to: Cell): void { to.held = from.v; }
function copyBag(from: Bag, to: Cell): void { to.held = from[KEYS[1]]; }
function writeNumbers(boxes: any): void {
  for (let j = 0; j < PER; j++) {
    const o = boxes[j];
    o[KEYS[1]] = j;
  }
}
function writeBooleans(bags: any): void {
  for (let j = 0; j < PER; j++) {
    const o = bags[j];
    o[KEYS[1]] = true;
  }
}
function move(g: number): void {
  const group = groupsOf(chain)[g];
  for (let k = 0; k < PER; k++) {
    copyBox(group.boxes[k], boxCells[g * PER + k]);
    copyBag(group.bags[k], bagCells[g * PER + k]);
  }
  writeNumbers(group.boxes);
  writeBooleans(group.bags);
}

class Count { moved = 0; lost = 0; }
const numbers = new Count();
const booleans = new Count();
function check(cells: Cell[], count: Count): void {
  for (let i = 0; i < GROUPS * PER; i++) {
    const x = cells[i].held;
    if (x === null) continue;
    count.moved++;
    if (x.a !== i || x.b !== i * 3 + 1) count.lost++;
  }
}
async function main(): Promise<void> {
  for (let trial = 0; trial < TRIALS; trial++) {
    fill();
    churn();
    let next = 0;
    for (let round = 0; round < ROUNDS; round++) {
      burst(round);
      for (let w = 0; w < WAITS; w++) {
        // The collector marks inside this wait.
        await wait(5);
        move(next);
        next += 1;
      }
    }
    churn();
    check(boxCells, numbers);
    check(bagCells, booleans);
  }
  console.log("number over an own slot: moved", numbers.moved, "lost", numbers.lost);
  console.log("boolean over an added key: moved", booleans.moved, "lost", booleans.lost);
  console.log(survivors.length, sum);
}
main();
export {};
