// An object that is popped from an old array while a full collection marks, and
// then stored into an object that the mark has already scanned, stays alive.
//
// The mark visits objects in order of their distance from the roots. The cells
// are close to the roots. The stacks are reachable only through a long chain of
// links. While the mark walks the chain, the cells are scanned and the stacks
// are not. An Item that moves from a stack into a cell at that time is kept only
// by the SATB log of the `pop`.
//
// No GC setting is needed. A program that is about to wait can open the next
// full collection early, and the collection marks in slices while the program
// waits. Each round allocates buffers, then pops between short timers.
const TRIALS = 4;
const CHAIN = 400000;
const STACKS = 8000;
const ROUNDS = 6;
const WAITS = 12;
const MOVES = 100;
const BURST = 400;

class Item {
  a: number;
  b: number;
  constructor(id: number) { this.a = id; this.b = id * 3 + 1; }
}
class Stack {
  items: Item[] = [];
  take(): Item | undefined { return this.items.pop(); }
  give(x: Item): void { this.items.push(x); }
}
class Cell { held: Item | null = null; }
class Link { next: Link | null = null; stacks: Stack[] | null = null; }

const cells: Cell[] = [];
function buildChain(): Link {
  const last = new Link();
  last.stacks = [];
  for (let i = 0; i < STACKS; i++) {
    last.stacks.push(new Stack());
    cells.push(new Cell());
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
// No variable holds the stacks, because that would put them close to the roots.
function stacksOf(first: Link): Stack[] {
  let link = first;
  while (link.next !== null) link = link.next;
  return link.stacks!;
}

// Buffers of this size are allocated in the old generation, so it grows.
let sum = 0;
function burst(round: number): void {
  for (let i = 0; i < BURST; i++) {
    const bytes = new Uint8Array(20000);
    bytes[i] = round + 1;
    sum += bytes[i];
  }
}
// Allocates enough to promote the live objects to the old generation. One Item
// in eight survives, so that new Items can reuse the memory of a lost one.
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
  const stacks = stacksOf(chain);
  for (let i = 0; i < STACKS; i++) {
    cells[i].held = null;
    while (stacks[i].items.length) stacks[i].take();
    stacks[i].give(new Item(i));
  }
}
// No variable holds the Item after this returns.
function popInto(from: Stack, to: Cell): void {
  const x = from.take();
  if (x !== undefined) to.held = x;
}
function move(start: number): void {
  const stacks = stacksOf(chain);
  const end = Math.min(start + MOVES, STACKS);
  for (let i = start; i < end; i++) popInto(stacks[i], cells[i]);
}

let lost = 0;
let moved = 0;
function check(): void {
  for (let i = 0; i < STACKS; i++) {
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
        next += MOVES;
      }
    }
    churn();
    check();
  }
  console.log('moved', moved, 'lost', lost, survivors.length, sum);
}
main();
export {};
