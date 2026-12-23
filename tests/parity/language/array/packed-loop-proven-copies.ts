// Packed loop copies whose operands are all proven: an element store of its
// own element, a read at an enclosing loop's counter, a read at a computed
// index and a masked window. Each also runs on arrays the copy's entry test
// refuses (a hole, a string, a short array), which must give the same answer.
function nums(n: number): number[] { const a: number[] = []; for (let i = 0; i < n; i++) a.push(i % 7 + 0.25); return a; }

// `a[i] = a[i] + 1`
function bump(a: number[], rounds: number): number {
  for (let r = 0; r < rounds; r++) {
    for (let i = 0; i < a.length; i++) {
      a[i] = a[i] + 1;
    }
  }
  return a[0] + a[a.length - 1];
}
console.log("bump", bump(nums(1000), 5));
{ const a: any[] = nums(10); a[3] = "x"; console.log("bump string", bump(a as any, 2), a[3]); }
{ const a: any[] = nums(10); delete a[4]; console.log("bump hole", bump(a as any, 2), a[4]); }
{ const a: any[] = nums(10); a[5] = { valueOf() { return 100; } }; console.log("bump object", bump(a as any, 1), a[5]); }

// `s = s + a[i] + a[j]`, `i` the enclosing loop's counter
function nested(a: number[], extra: number): number {
  let s = 0;
  for (let i = 0; i < a.length + extra; i++) {
    for (let j = 0; j < a.length; j++) {
      s = s + a[i] + a[j];
    }
  }
  return s;
}
console.log("nested", nested(nums(300), 0));
console.log("nested past the end", nested(nums(20), 2));
{ const a: any[] = nums(20); a[7] = "7"; const s = String(nested(a as any, 0)); console.log("nested string", s.length, s.slice(0, 24)); }

// `s = s + a[i * n + k] * b[k * n + j]`
function matmul(a: number[], b: number[], c: number[], n: number): number {
  for (let i = 0; i < n; i++) {
    for (let j = 0; j < n; j++) {
      let s = 0;
      for (let k = 0; k < n; k++) {
        s = s + a[i * n + k] * b[k * n + j];
      }
      c[i * n + j] = s;
    }
  }
  let t = 0;
  for (let i = 0; i < c.length; i++) t = t + c[i];
  return t;
}
{ const n = 24; console.log("matmul", matmul(nums(n * n), nums(n * n), nums(n * n), n)); }
{ const n = 8; console.log("matmul short", matmul(nums(n * n), nums(n * n - 3), nums(n * n), n)); }
{ const n = 8; const b: any[] = nums(n * n); b[9] = "2"; console.log("matmul string", matmul(nums(n * n), b as any, nums(n * n), n)); }

// A masked window: `s = s * x[i & 63] + x[(i * 7) & 63]`
function masked(x: number[], n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    s = s * x[i & 63] + x[(i * 7) & 63];
  }
  return s;
}
function smallNums(): number[] { const a: number[] = []; for (let i = 0; i < 64; i++) a.push((i % 5) * 0.01); return a; }
console.log("masked", masked(smallNums(), 2000000));
{ const x: any[] = smallNums(); x[63] = "1"; console.log("masked string", String(masked(x as any, 100)).length); }
{ const x = smallNums(); x.length = 40; console.log("masked short", masked(x, 100)); }
// The same window with an allocation in the body: the loop keeps its poll.
function maskedAlloc(x: number[], n: number): number {
  let s = 0;
  let keep: any = null;
  for (let i = 0; i < n; i++) {
    s = s * x[i & 63] + x[(i * 7) & 63];
    keep = { i, s };
  }
  return s + keep.i;
}
console.log("masked alloc", maskedAlloc(smallNums(), 300000));
