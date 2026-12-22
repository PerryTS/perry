// Loops and expressions that write `x` or `len` after the test.
const tbl = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
function use(n: number): number {
  return n & 1;
}
function s(x: number): string {
  return x + "," + (x | 0);
}
function body(len: number, start: number): string {
  let x = start;
  let o = "";
  while (len - x > 3) {
    o += s(x) + (x <= 8) + tbl[x] + ";";
    x += 5;
    o += s(x) + (x <= 8) + tbl[x] + ";";
  }
  return o + "end" + s(x) + (x >= 9);
}
function nested(len: number, start: number): string {
  let x = start;
  let o = "";
  while (len - x > 3) {
    const t = use(x) + use((x = x + 50));
    o += t + ":" + s(x) + (x <= 8) + tbl[x] + ";";
    use((x -= 45));
    o += s(x) + (x <= 8) + tbl[x] + ";";
  }
  return o;
}
function named(len: number, start: number): string {
  let x = start;
  let o = "";
  for (;;) {
    const r = len - x;
    if (r < 4) break;
    o += s(x) + (x <= 8) + tbl[x] + ";";
    o += use(x) + use((x = x * 2 + 7)) + ":" + s(x) + (x <= 8) + tbl[x] + ";";
  }
  return o + "end" + s(x) + (x <= 8);
}
function closed(len: number, start: number): string {
  let x = start;
  const bump = () => {
    x += 40;
  };
  let o = "";
  while (len - x > 3) {
    bump();
    o += s(x) + (x <= 8) + tbl[x] + ";";
    x -= 34;
  }
  return o + s(x);
}
function closedNamed(len: number, start: number): string {
  let x = start;
  const bump = () => {
    x += 40;
    return 1;
  };
  let o = "";
  for (;;) {
    const r = len - x;
    if (r < 4) return o;
    o += bump() + ":" + s(x) + (x <= 8) + tbl[x] + ";";
    x -= 34;
  }
}
function closedLen(len: number, x: number): string {
  let n = len & 255;
  const grow = () => {
    n = 500;
  };
  const r = n - x;
  if (r < 4) return "small" + s(x);
  grow();
  if (n - x < 4) return "never" + s(x);
  return s(x) + (x <= 8) + tbl[x] + n;
}
function fin(len: number, start: number): string {
  let x = start;
  let o = "";
  while (len - x > 3) {
    try {
      if (x % 2 === 0) continue;
      o += "t" + s(x) + (x <= 8) + ";";
      if (x === 7) throw new Error("e");
    } catch {
      x += 100;
      o += "c" + s(x) + (x <= 8) + ";";
      x -= 100;
    } finally {
      x += 3;
      o += "f" + s(x) + (x <= 8) + tbl[x] + ";";
    }
    o += "a" + s(x) + (x <= 8) + tbl[x] + ";";
  }
  return o;
}
function finNamed(len: number, x: number): string {
  let o = "";
  const r = len - x;
  if (r < 4) return "small";
  try {
    o += s(x);
    if (x === 5) throw new Error("e");
  } catch {
    o += "c" + s(x);
  } finally {
    x = x + 900;
  }
  return o + s(x) + (x <= 8) + tbl[x];
}
function cont(len: number, start: number): string {
  let x = start;
  let o = "";
  for (let i = 0; i < 20; i++) {
    const r = len - x;
    if (r < 4) {
      x -= 9;
      o += "b" + s(x) + (x <= 8) + ";";
      continue;
    }
    if (i % 3 === 1) {
      x += 30;
      o += "k" + s(x) + (x <= 8) + tbl[x] + ";";
      continue;
    }
    o += s(x) + (x <= 8) + tbl[x] + ";";
    x += 2;
  }
  return o;
}
function lenUp(len: number, x: number): string {
  let n = len;
  let o = "";
  for (let i = 0; i < 4 && n - x > 3; i++) {
    n = 1000 - i;
    x += 200;
    o += s(x) + (x <= 8) + (n - x > 3) + ";";
    n = n + 1;
  }
  return o + n;
}
function lenDown(len: number, x: number): string {
  let n = len;
  let o = "";
  while (n - x > 3) {
    use((n = n - 1));
    o += s(x) + (x <= 8) + (n - x) + tbl[x] + ";";
  }
  return o + n;
}
function update(len: number): string {
  let o = "";
  let last = 0;
  for (let x = 0; len - x > 3; last = x, x += 6) o += s(x) + tbl[x] + ";";
  let y = 0;
  for (; len - y > 3; y += 7);
  return o + last + ":" + s(y) + (y >= 9) + tbl[y];
}
function doLoop(len: number, start: number): string {
  let x = start;
  let o = "";
  do {
    o += s(x) + (x <= 8) + tbl[x] + ";";
    x += 4;
  } while (len - x > 3);
  return o + s(x) + (x <= 8);
}
function labelled(len: number, start: number): string {
  let x = start;
  let o = "";
  outer: while (len - x > 3) {
    for (let j = 0; j < 3; j++) {
      x += 3;
      if (x > 6) continue outer;
      o += s(x) + (x <= 8) + tbl[x] + ";";
    }
  }
  return o + s(x) + (x <= 8);
}
// The test itself writes an operand.
function inTest(len: number, start: number): string {
  let x = start;
  let o = "";
  if (len - x > 3 && use((x = 100)) === 0) o += s(x) + (x <= 8) + tbl[x];
  x = start;
  if (len - x > ((x = 200), 3)) o += s(x) + (x <= 8) + tbl[x];
  x = start;
  if (len - (x += 2) > 3) o += s(x) + (x <= 8) + tbl[x];
  x = start;
  if (len - x++ > 3) o += s(x) + (x <= 8) + tbl[x];
  x = start;
  let n = len;
  if (n - x < 4 || use((n = 0)) === 1) return o + "r" + s(x) + n;
  return o + s(x) + (x <= 8) + tbl[x] + n;
}
function inWhile(len: number, start: number): string {
  let x = start;
  let o = "";
  while (len - x > 3 && (x += 7) > 0) o += s(x) + (x <= 8) + tbl[x] + ";";
  return o;
}
function lenInTest(len: number, x: number): string {
  let n = len;
  if (n - x > use((n = 7))) return s(x) + (x <= 6) + (x <= 7) + tbl[x] + n;
  return "no" + s(x) + n;
}
function small(n: number, p: number): boolean {
  return n - p < 4;
}
function helper(len: number, x: number): string {
  if (small(len, x)) return "small" + s(x);
  return s(x) + (x <= 8) + tbl[x];
}
function takes(n: number, p: number, _w: number): boolean {
  return n - p < 4;
}
function helperWrites(len: number, start: number): string {
  let x = start;
  if (takes(len, x, (x = 300))) return "small" + s(x);
  return s(x) + (x <= 8) + tbl[x];
}
function sw(len: number, start: number): string {
  let x = start;
  let o = "";
  while (len - x > 3) {
    switch (x % 3) {
      case 0:
        x += 11;
      case 1:
        o += s(x) + (x <= 8) + tbl[x] + ";";
        x += 1;
        break;
      default:
        x += 2;
        continue;
    }
    o += s(x) + (x <= 8) + ";";
  }
  return o + s(x);
}
for (let i = 0; i < 14; i++) {
  console.log("body", i, body(12, i));
  console.log("nested", i, nested(12, i));
  console.log("named", i, named(12, i));
  console.log("closed", i, closed(12, i));
  console.log("closedNamed", i, closedNamed(12, i));
  console.log("closedLen", i, closedLen(12, i));
  console.log("fin", i, fin(12, i));
  console.log("finNamed", i, finNamed(12, i));
  console.log("cont", i, cont(12, i));
  console.log("lenUp", i, lenUp(12, i));
  console.log("lenDown", i, lenDown(12, i));
  console.log("doLoop", i, doLoop(12, i));
  console.log("labelled", i, labelled(12, i));
  console.log("inTest", i, inTest(12, i));
  console.log("inWhile", i, inWhile(12, i));
  console.log("lenInTest", i, lenInTest(12, i));
  console.log("helper", i, helper(12, i), helperWrites(12, i));
  console.log("sw", i, sw(12, i));
}
console.log(update(12));
