// Captured mutable Number bindings updated from closures: ++/--, compound
// assignment, prefix and postfix values, several closures sharing one cell.
function scan(d: number): number {
  let c = 0, o = 0;
  function bit(): number {
    if (c > 0) { c--; return 1; }
    o++;
    c = 7;
    return 0;
  }
  let s = 0;
  for (let i = 0; i < d; i++) s += bit();
  return s + o;
}
console.log(scan(1000000));

function reader(data: number[], offset: number) {
  let bitsData = 0, bitsCount = 0;
  const start = offset;
  function readBit(): number {
    if (bitsCount > 0) {
      bitsCount--;
      return (bitsData >> bitsCount) & 1;
    }
    bitsData = data[offset++];
    bitsCount = 7;
    return bitsData >>> 7;
  }
  let v = 0;
  for (let i = 0; i < 40; i++) v = (v * 2 + readBit()) % 1000003;
  offset += 2;
  return [v, offset - start, bitsCount];
}
console.log(reader([0xA5, 0x3C, 0xFF, 0x00, 0x81, 0x7E, 1, 2], 1).join(" "));

function shared() {
  let n = 10;
  const inc = () => n++;
  const dec = () => --n;
  const add = (k: number) => { n += k; return n; };
  const mul = () => { n *= 3; return n; };
  const out: number[] = [];
  out.push(inc(), inc(), dec(), add(5), mul(), n);
  out.push(n-- - --n, n);
  return out.join(",");
}
console.log(shared());

function counters() {
  const fs: Array<() => number> = [];
  for (let i = 0; i < 4; i++) {
    let k = i * 10;
    fs.push(() => ++k + 0.5);
  }
  let t = 0;
  for (let r = 0; r < 3; r++) for (const f of fs) t += f();
  return t;
}
console.log(counters());

function nested() {
  let depth = 0;
  function outer(): number {
    depth++;
    const inner = () => { depth += 0.25; return depth; };
    return inner() + (depth > 3 ? 0 : outer());
  }
  return [outer(), depth];
}
console.log(nested().join(" "));
