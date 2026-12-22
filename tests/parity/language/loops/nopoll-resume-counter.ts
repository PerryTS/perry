// A loop with no call in its fast path runs as a call-free copy, and leaves
// for the ordinary loop at the first read that needs a call (here a typed
// array read past its end). The ordinary loop must resume at the iteration
// the copy stopped at, with the counter and the integer locals it carried.
// The bounds come from array destructuring so they are not constants (#17397).

const b = new Uint8Array(256);

function flip(n: number): number {
  let a = 225;
  for (let i = 0; i < n; i++) {
    if (b[a] === 1) a = 1;
    else a = (4294967295 - a) >>> 0;
  }
  return a;
}

function fromFive(m: number): number {
  let a = 225;
  for (let i = 5; i < m; i++) {
    if (b[a] === 1) a = 1;
    else a = (4294967295 - a) >>> 0;
  }
  return a;
}

function carried(n: number): number {
  let c = 0;
  for (let i = 0; i < n; i++) {
    if (b[i * 100] === 1) c = 7;
    else c = (c + i) | 0;
  }
  return c;
}

function counted(n: number): number {
  let seen = 0;
  for (let i = 0; i < n; i++) {
    if (b[i * 100] === 1) seen = -1;
    else seen = i;
  }
  return seen;
}

// The copy leaves at the `%`, with every index in bounds, after `h` has
// become an integer: the ordinary loop then takes its indexed region.
const v = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]);

function region(v: Float64Array, n: number, k: number): number {
  let h = 0.5;
  for (let i = 0; i < n; i++) {
    const t = v[i];
    if (i < 3) h = (h + t) | 0;
    else h = (h + (t + 0.5) % k) | 0;
  }
  return h;
}

function regionFromTwo(v: Float64Array, n: number, k: number): number {
  let h = 0.5;
  for (let i = 2; i < n; i++) {
    if (v[i] < 4) h = (h ^ v[i]) | 0;
    else h = (h + (i % k)) | 0;
  }
  return h;
}

// The indexed region counts in integers, which have no -0.
function negativeZeroStart(n: number): number {
  let s = 0;
  for (let i = -0; i < n; i++) s = s + 1 / i + v[i];
  return s;
}

const [two, three, seven, six] = [2, 3, 7, 6];
const [eight, five, one] = [8, 5, 1];
console.log("flip", flip(two), flip(three));
console.log("fromFive", fromFive(seven));
console.log("carried", carried(six));
console.log("counted", counted(six));
console.log("literal", flip(2), carried(6));
console.log("region", region(v, eight, five), regionFromTwo(v, eight, five));
console.log("negativeZeroStart", negativeZeroStart(one));
