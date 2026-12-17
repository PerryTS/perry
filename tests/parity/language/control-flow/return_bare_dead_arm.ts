// R-BARE-RETURN: `return;` returns undefined exactly as `return undefined;`,
// in an arm that runs and in an arm that never runs.
function bitReader(bytes: number[]) {
  let pos = 0;
  let bitsData = 0;
  let bitsCount = 0;
  function readBit(): number | null {
    if (bitsCount > 0) {
      bitsCount--;
      return (bitsData >> bitsCount) & 1;
    }
    bitsData = bytes[pos++ % bytes.length];
    bitsCount = 7;
    return (bitsData >>> 7) & 1;
  }
  // The null arm never runs: readBit never returns null.
  function receive(length: number) {
    let n = 0;
    while (length > 0) {
      const bit = readBit();
      if (bit === null) return;
      n = (n << 1) | bit;
      length--;
    }
    return n;
  }
  function receiveAndExtend(length: number) {
    if (length === 1) return readBit() ? 1 : -1;
    const n = receive(length);
    if (n >= 1 << (length - 1)) return n;
    return n + (-1 << length) + 1;
  }
  return { receive, receiveAndExtend };
}

const r = bitReader([0xa5, 0x3c, 0xff, 0x00, 0x81]);
let acc = 0;
for (let i = 1; i < 40; i++) acc = (acc * 31 + (r.receiveAndExtend((i % 7) + 1) as number)) | 0;
console.log("acc", acc, r.receive(5), typeof r.receive(0));

// A bare return in an arm that runs.
function pick(x: number) {
  if (x < 0) return;
  if (x > 100) {
    return;
  }
  return x * 2;
}
console.log(pick(3), pick(-1), pick(200), String(pick(-5)), pick(0) === 0);

// A bare return in an arm that never runs, in a method.
class Box {
  v = 4;
  get(k: string) {
    if (typeof k !== "string") return;
    return this.v + k.length;
  }
  maybe(flag: boolean) {
    if (flag) return;
    return this.v;
  }
}
const b = new Box();
console.log(b.get("abc"), b.maybe(true), b.maybe(false));

// Bare return after a try/finally and in an arrow.
const f = (n: number) => {
  try {
    if (n === 7) return;
  } finally {
    acc++;
  }
  return n + 1;
};
console.log(f(1), f(7), acc);

// Generators and async functions with a bare return.
function* gen(n: number) {
  for (let i = 0; i < n; i++) {
    if (i === 100) return;
    yield i;
  }
  return;
}
console.log([...gen(4)].join(","), JSON.stringify(gen(0).next()));
async function af(x: number | null) {
  if (x === null) return;
  return x + 1;
}
af(2).then((v) => console.log("async", v));
af(null).then((v) => console.log("async", v));
