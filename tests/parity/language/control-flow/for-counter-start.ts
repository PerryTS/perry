// R-I32-START: a counted loop whose start is not an int32 literal. The i32
// copy admits the start once at entry; every start it cannot hold exactly
// (-0, NaN, fractions, values at or past 2^31, non-Numbers) runs the
// ordinary loop. Every loop is capped: -Infinity++ stays -Infinity.

function sumFrom(a: number[], start: any, end: number): number {
  let c = 0;
  let steps = 0;
  for (let i = start; i < end; i++) {
    c = c + (a[i] === undefined ? 1 : a[i]);
    if (++steps > 40) break;
  }
  return c;
}

function lastFrom(start: any, end: number): any {
  let i = start;
  let steps = 0;
  for (i = start; i < end; i++) {
    if (++steps > 40) break;
  }
  return i;
}

function countFrom(start: any, end: number): number {
  let n = 0;
  for (let i = start; i < end; i++) {
    n++;
    if (n > 20) break;
  }
  return n;
}

function seen(start: any, end: number): string {
  const out: string[] = [];
  for (let i = start; i < end; i++) {
    out.push(String(i) + ":" + String(Object.is(i, -0)));
    if (out.length > 6) break;
  }
  return out.join(",");
}

function compareFrom(a: Uint32Array, b: Uint32Array, start: number, end: number): boolean {
  for (let at = start; at < end; at++) {
    if (a[at] !== b[at]) {
      return false;
    }
  }
  return true;
}

function modifiedInBody(start: number, end: number): string {
  const out: number[] = [];
  for (let i = start; i < end; i++) {
    out.push(i);
    if (i % 3 === 0) i += 2;
  }
  return out.join(",");
}

function divides(start: number, end: number): string {
  const out: number[] = [];
  for (let i = start; i < end; i++) {
    out.push(1 / i);
  }
  return out.join(",");
}

const a = [1, 2, 3, 4, 5, 6, 7, 8];
const starts: any[] = [0, 2, -3, -0, 0.5, 1.5, NaN, "2", undefined, null, Infinity, -Infinity];
for (const s of starts) {
  console.log("sum", String(s), sumFrom(a, s, 8));
  console.log("last", String(s), String(lastFrom(s, 4)), Object.is(lastFrom(s, 4), -0));
  console.log("count", String(s), countFrom(s, 5));
  console.log("seen", String(s), seen(s, 3));
}

// -0 start, empty loop: the counter must stay -0.
console.log("negzero empty", Object.is(lastFrom(-0, -5), -0));
console.log("negzero 1/i", divides(-0, 2));

// Starts near 2^31: the bound limits the i32 copy, the start is checked.
const big = 2147483647;
console.log("near max", countFrom(big - 3, big), lastFrom(big - 3, big));
console.log("at max", countFrom(big, big), lastFrom(big, big));
console.log("past max", countFrom(big + 1, big + 4), lastFrom(big + 1, big + 4));
console.log("cross max", countFrom(big - 2, big + 2), lastFrom(big - 2, big + 2));
console.log("min", countFrom(-2147483648, -2147483645), lastFrom(-2147483648, -2147483645));
console.log("below min", countFrom(-2147483650, -2147483646), lastFrom(-2147483650, -2147483646));

// Typed-array compare from a variable start (the TUI row compare shape).
const x = new Uint32Array([1, 2, 3, 4, 5, 6]);
const y = new Uint32Array([1, 2, 9, 4, 5, 6]);
console.log("cmp", compareFrom(x, y, 3, 6), compareFrom(x, y, 0, 6), compareFrom(x, y, 2.5, 6));
console.log("cmp neg", compareFrom(x, y, -2, 2), compareFrom(x, y, NaN, 6));

// Counter modified in the body.
console.log("mod", modifiedInBody(1, 12), modifiedInBody(-0, 7), modifiedInBody(0.5, 6));
