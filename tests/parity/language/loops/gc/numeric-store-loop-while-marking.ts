// An object that a loop of numeric stores overwrites in an old object while a
// full collection marks, and that an object the mark has already scanned keeps,
// stays alive.
//
// `for r, for j: o = boxes[j]; o[K[r % 2]] = number` runs as raw stores after
// one check of all the boxes, or as ordinary computed-key stores while a
// collection marks. Round r = 0 takes the ordinary stores and writes
// only `a`; round r = 1 is the first to write `v`, which still names an Item.
// A collection that marks in steps keeps what was reachable when it began, so
// a store that drops a reference from an old object must log the word.
//
// The marking goes by distance from the roots: the cells are near, the boxes
// hang at the end of a long chain. While the mark walks the chain, every cell
// is scanned and no box is, so an Item copied from a box into a cell is kept
// by the log of the overwriting store alone. A program that is about to wait
// opens the next full collection early and marks while it waits; each round
// allocates a burst of buffers, then moves Items between short timers.
const TRIALS = 4;
const CHAIN = 1600000;
const GROUPS = 80;
const PER = 100;
const ROUNDS = 6;
const WAITS = 12;
const BURST = 2000;

class Item {
  a: number;
  b: number;
  constructor(id: number) { this.a = id; this.b = id * 3 + 1; }
}
class Box {
  a: any = 0;
  v: any = null;
}
class Cell { held: Item | null = null; }
class Link { next: Link | null = null; groups: Box[][] | null = null; }

const cells: Cell[] = [];
function buildChain(): Link {
  const last = new Link();
  last.groups = [];
  for (let i = 0; i < GROUPS; i++) {
    const g: Box[] = [];
    for (let k = 0; k < PER; k++) {
      g.push(new Box());
      cells.push(new Cell());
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
// No variable keeps the groups: that would bring them near.
function groupsOf(first: Link): Box[][] {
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
      cells[i * PER + k].held = null;
      groups[i][k].v = new Item(i * PER + k);
    }
  }
}
function copyInto(from: Box, to: Cell): void { to.held = from.v; }
function overwrite(boxes: any): void {
  const K: any = ["a", "v"];
  for (let r = 0; r < 40; r++) {
    for (let j = 0; j < 100; j++) {
      const o = boxes[j];
      o[K[r % 2]] = r + j;
    }
  }
}
function move(g: number): void {
  const boxes = groupsOf(chain)[g];
  for (let k = 0; k < PER; k++) copyInto(boxes[k], cells[g * PER + k]);
  overwrite(boxes);
}

let lost = 0;
let moved = 0;
function check(): void {
  for (let i = 0; i < GROUPS * PER; i++) {
    const x = cells[i].held;
    if (x === null) continue;
    moved++;
    if (x.a !== i || x.b !== i * 3 + 1) lost++;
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
    check();
  }
  console.log('moved', moved, 'lost', lost, survivors.length, sum);
}
main();
export {};
