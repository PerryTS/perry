// Float64Array lanes written through a BigUint64Array view can hold any bit
// pattern, including the ones a NaN-boxing engine uses for its own pointers
// and strings. Read as numbers they are all NaN: the comparator must only ever
// see NaN, and sort/toSorted must keep every element.
const tags = [0x7ffdn, 0x7fffn, 0x7ffcn, 0x7ff9n];
for (const n of [8, 65, 300]) {
  for (const inPlace of [true, false]) {
    const bits = new BigUint64Array(n);
    for (let i = 0; i < n; i++) bits[i] = (tags[i % tags.length] << 48n) | BigInt(0x10000 + 8 * i);
    const floats = new Float64Array(bits.buffer);
    let calls = 0;
    let notNaN = 0;
    const cmp = (a: number, b: number) => {
      calls++;
      if (!Number.isNaN(a)) notNaN++;
      if (!Number.isNaN(b)) notNaN++;
      return ((Math.imul(calls, 2654435761) >>> 7) % 3) - 1;
    };
    const out = inPlace ? floats.sort(cmp) : floats.toSorted(cmp);
    let nans = 0;
    for (let i = 0; i < out.length; i++) if (Number.isNaN(out[i])) nans++;
    console.log(n, inPlace ? "sort" : "toSorted", calls > 0, notNaN, out.length, nans, out === floats);
  }
}
