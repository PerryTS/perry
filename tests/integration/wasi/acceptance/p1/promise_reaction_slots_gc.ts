// An async function parked on a pending promise is reachable only through that
// promise's reaction slots (`on_fulfilled`, `on_rejected`, `next`). Settling the
// promise hands the step closure to the job queue and clears the slots, and
// while an old-generation mark is open each clear must log the reference it
// drops. On wasm32 the three slots are adjacent four-byte pointers, so the
// store helper that read and wrote eight bytes took the neighbouring slot for
// the pointer's high half: the log rejected the word, the step closure (and the
// boxes holding the parked frame's locals) was swept while it was queued, and
// the frame woke up over freed memory.
//
// A ballast heap keeps each old-generation mark open across many event-loop
// turns, and a heap limit makes the collector run often. Every worker keeps an
// object across its awaits and checks it, and the sum of its counters, after
// each one.
const BALLAST = 150000;
const WORKERS = 300;
const ROUNDS = 400;

const ballast: any[] = [];
for (let i = 0; i < BALLAST; i++) ballast.push({ id: i, label: "b" + i, pair: [i, i + 1] });

function sleep(ms: number): Promise<number> {
  return new Promise<number>((resolve) => setTimeout(() => resolve(ms), ms));
}

async function worker(i: number): Promise<number> {
  let bad = 0;
  for (let r = 0; r < ROUNDS; r++) {
    const held = { id: i, round: r, tag: "w" + i + "r" + r, nums: [i, r, i + r] };
    const ms = 1 + ((i + r) % 5);
    const got = await sleep(ms);
    if (got !== ms || held.id !== i || held.round !== r || held.tag !== "w" + i + "r" + r || held.nums[2] !== i + r) {
      bad++;
    }
  }
  return bad;
}

const jobs: Promise<number>[] = [];
for (let i = 0; i < WORKERS; i++) jobs.push(worker(i));
const results = await Promise.all(jobs);
let bad = 0;
for (const b of results) bad += b;
console.log(WORKERS, ROUNDS, bad, ballast.length);
