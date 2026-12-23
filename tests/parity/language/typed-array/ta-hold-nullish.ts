// R-TA-HOLD-NULLISH + one-site holds: a loop holds a typed-array binding that
// may be `undefined` or `null` (the jpeg dequant shape: blocks[r][c] and
// quantizationTables[idx]); one access per iteration is enough. A nullish
// receiver must throw node's TypeError at the very access that reaches it,
// after every side effect of the earlier iterations.
function dequant(zz, qt, out) {
  for (let i = 0; i < out.length; i++) out[i] = zz[i] * qt[i];
}

function late(zz, out) {
  let s = 0;
  for (let i = 0; i < out.length; i++) {
    out[i] = i * 10;
    if (i >= 3) s += zz[i];
  }
  return s;
}

function lateStore(zz, out) {
  for (let i = 0; i < out.length; i++) {
    out[i] = i + 100;
    if (i >= 5) zz[i] = i;
  }
}

function oneSite(a) {
  let s = 0;
  for (let i = 0; i < a.length; i++) s += a[i];
  return s;
}

const show = (t) => Array.from(t).join(",");
const blocks = [new Int32Array([1, 2, 3, 4, 5, 6, 7, 8]), undefined, new Int32Array(8), null];
const tables = [new Uint16Array([2, 2, 2, 2, 3, 3, 3, 3]), undefined];

for (let k = 0; k < 4; k++) {
  for (let q = 0; q < 2; q++) {
    const out = new Int32Array(8);
    try {
      dequant(blocks[k], tables[q], out);
      console.log("dequant", k, q, show(out));
    } catch (e) {
      console.log("dequant", k, q, e.constructor.name, e.message, show(out));
    }
  }
}
for (let k = 0; k < 4; k++) {
  const out = new Int32Array(8);
  try {
    console.log("late", k, late(blocks[k], out), show(out));
  } catch (e) {
    console.log("late", k, e.constructor.name, e.message, show(out));
  }
  const out2 = new Uint8Array(8);
  try {
    lateStore(blocks[k], out2);
    console.log("lateStore", k, show(out2), blocks[k] ? show(blocks[k]) : String(blocks[k]));
  } catch (e) {
    console.log("lateStore", k, e.constructor.name, e.message, show(out2));
  }
}
console.log("oneSite", oneSite(new Float64Array([1.5, 2.5, 3])), oneSite(new Uint8Array(0)));
