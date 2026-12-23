// A loop-carried integer local keeps its integer form inside an indexed
// typed-array loop: `length`, `distance` and `minLength` below are whole
// numbers on every path; the inner loop selects them and never rebuilds them.
const MIN_MATCH = 3;
const MAX_MATCH = 258;
const WINDOW = 32768;
const BLOCK = 4096;
const distSym = new Uint8Array(WINDOW + 1);
const distExtraCnt = new Uint8Array(WINDOW + 1);
const matchStarts = new Uint32Array(BLOCK + 1);
const matchCache = new Uint32Array(BLOCK * 8);
const matchDist = new Uint16Array(BLOCK);
const pathCost = new Uint32Array(BLOCK + 1);
const pathLen = new Uint16Array(BLOCK);
const lengthCosts = new Uint8Array(MAX_MATCH + 1);

let seed = 12345;
function rnd(n: number): number {
  seed = (Math.imul(seed, 1103515245) + 12345) >>> 0;
  return (seed >>> 8) % n;
}

function findOptimalPath(
  data: Uint8Array, start: number, size: number,
  literalCosts: Uint8Array, distanceCosts: Uint8Array,
): void {
  pathCost[size] = 0;
  for (let i = size - 1; i >= 0; i--) {
    let cost = (literalCosts[data[start + i]] || 12) + pathCost[i + 1];
    let length = 1;
    let distance = 0;
    let minLength = MIN_MATCH;
    for (let m = matchStarts[i]; m < matchStarts[i + 1]; m++) {
      const match = matchCache[m];
      const max = Math.min(match >>> 16, size - i);
      const dist = (match & 0xffff) + 1;
      const distanceCost = (distanceCosts[distSym[dist]] || 12) + distExtraCnt[dist];
      let best = cost - distanceCost;
      for (let len = minLength; len <= max; len++) {
        const trial = lengthCosts[len] + pathCost[i + len];
        if (trial < best) {
          best = trial;
          length = len;
          distance = dist;
        }
      }
      cost = best + distanceCost;
      minLength = max + 1;
    }
    pathCost[i] = cost;
    pathLen[i] = length;
    matchDist[i] = distance;
  }
}

// The same carried locals around the region's entry: a start below zero, a
// bound past the array and past 2^31, an empty loop.
function lastBelow(costs: Uint8Array, from: number, to: number, limit: number): number {
  let at = -1;
  let count = 0;
  for (let k = from; k <= to; k++) {
    if (costs[k] < limit) {
      at = k;
      count = count + 1;
    }
  }
  return at * 1000 + count;
}

// Counting down from a carried integer, with a carried integer result.
function firstAbove(costs: Uint8Array, from: number, limit: number): number {
  let at = -1;
  let seen = 0;
  for (let k = from; k >= 0; k--) {
    seen = seen + costs[k];
    if (costs[k] > limit) at = k;
  }
  return at * 100000 + seen;
}

// An int32 lane (`&`) and a uint32 lane (`>>>`) over integer locals, and an
// index built from an integer local that may pass 2^31.
function mix(bytes: Uint8Array, base: number, n: number, seed: number): number {
  let h = seed;
  let u = seed;
  const last = n;
  for (let j = 0; j < last; j++) {
    h = (h ^ bytes[base + j]) & 1048575;
    u = ((u << 5) ^ bytes[base + j]) >>> 0;
  }
  return h * 4294967296 + u;
}

// A search between two carried integer ends.
function lowerBound(sorted: Uint32Array, lo: number, hi: number, x: number): number {
  while (lo < hi) {
    const m = (lo + hi) >>> 1;
    if (sorted[m] < x) lo = m + 1;
    else hi = m;
  }
  return lo;
}

// A bit lane no iteration may write: the value it entered with leaves.
function maybeMix(bytes: Uint8Array, n: number, seed: number, limit: number): number {
  let h = Math.floor(seed);
  for (let j = 0; j < n; j++) {
    if (bytes[j] > limit) h = h ^ bytes[j];
  }
  return h;
}

// A `var` counter that starts at a carried integer and outlives its loop.
function countVar(costs: Uint8Array, from: number, rounds: number): string {
  let start = from | 0;
  let last = -1;
  let out = "";
  for (let r = 0; r < rounds; r++) {
    for (var k = start; k <= 258; k++) {
      if (costs[k] < 9) last = k;
    }
    out += k + ":" + last + " ";
    start = last + 1;
  }
  return out;
}

function fill(size: number, perPos: number): void {
  let m = 0;
  for (let i = 0; i < size; i++) {
    matchStarts[i] = m;
    const n = rnd(perPos + 1);
    let len = MIN_MATCH - 1;
    for (let k = 0; k < n && m < matchCache.length; k++) {
      len += 1 + rnd(40);
      if (len > MAX_MATCH) break;
      matchCache[m++] = ((len << 16) | rnd(WINDOW)) >>> 0;
    }
  }
  matchStarts[size] = m;
}

function sum(a: Uint32Array | Uint16Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (Math.imul(s, 31) + a[i]) >>> 0;
  return s;
}

function main(): void {
  const data = new Uint8Array(BLOCK + 64);
  const literalCosts = new Uint8Array(256);
  const distanceCosts = new Uint8Array(30);
  for (let i = 0; i < data.length; i++) data[i] = rnd(256);
  for (let i = 0; i < 256; i++) literalCosts[i] = rnd(4) === 0 ? 0 : 4 + rnd(10);
  for (let i = 0; i < 30; i++) distanceCosts[i] = rnd(5) === 0 ? 0 : 3 + rnd(9);
  for (let i = 0; i <= MAX_MATCH; i++) lengthCosts[i] = 5 + rnd(12);
  for (let i = 0; i <= WINDOW; i++) {
    distSym[i] = rnd(30);
    distExtraCnt[i] = rnd(14);
  }
  const reps = Number(process.argv[2] ?? "3");
  let h = 0;
  for (let r = 0; r < reps; r++) {
    for (const size of [BLOCK, 1, 2, 3, 257, 1000]) {
      for (const perPos of [0, 1, 3, 7]) {
        fill(size, perPos);
        findOptimalPath(data, r & 31, size, literalCosts, distanceCosts);
        h = (Math.imul(h, 131) + sum(pathCost, size) + sum(pathLen, size) + sum(matchDist, size)) >>> 0;
      }
    }
  }
  console.log("path", h, pathCost[0], pathLen[0], matchDist[0], pathLen[5], matchDist[5]);
  console.log("last", lastBelow(lengthCosts, 3, 258, 9), lastBelow(lengthCosts, 10, 9, 9),
    lastBelow(lengthCosts, 0, 0, 0), lastBelow(lengthCosts, 250, 258, 255),
    lastBelow(lengthCosts, -3, 4, 255), lastBelow(lengthCosts, 250, 300, 255),
    lastBelow(lengthCosts, 2147483646, 2147483653, 255), lastBelow(lengthCosts, -2, -1, 255));
  console.log("first", firstAbove(lengthCosts, 258, 14), firstAbove(lengthCosts, 0, 0),
    firstAbove(lengthCosts, -1, 0), firstAbove(lengthCosts, 300, 14), firstAbove(lengthCosts, 5, 255));
  console.log("mix", mix(data, 0, 4096, 1), mix(data, 4000, 160, 7), mix(data, 4000, 161, 7),
    mix(data, -1, 3, 9), mix(data, 4294967296, 2, 9), mix(data, 10, 0, 1048576 * 3 + 5), mix(data, 0, 5, 4294967295));
  console.log("maybe", maybeMix(data, 64, 5, 255), maybeMix(data, 64, 1099511627781, 255),
    maybeMix(data, 64, 1099511627781, 100), maybeMix(data, 64, -7, 100), maybeMix(data, 0, 1e15, 0),
    maybeMix(data, 64, 4294967295, 255), Object.is(maybeMix(data, 64, -0, 255), -0));
  console.log("var", countVar(lengthCosts, 0, 3), countVar(lengthCosts, -2, 2), countVar(lengthCosts, 300, 2));
  const sorted = new Uint32Array(1000);
  for (let i = 0; i < 1000; i++) sorted[i] = i * 3;
  console.log("bound", lowerBound(sorted, 0, 1000, 1500), lowerBound(sorted, 0, 1000, 0),
    lowerBound(sorted, 0, 1000, 5000), lowerBound(sorted, 10, 10, 7), lowerBound(sorted, 500, 20, 7),
    lowerBound(sorted, 990, 1004, 2990), lowerBound(sorted, 0, 1000, 1501));
}
main();
