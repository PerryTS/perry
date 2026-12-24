// Rule R-B1-CONV: a typed-array read under a computed key whose value is only
// an operand of a numeric operator. Under a key that is no canonical numeric
// string the read is an ordinary [[Get]] (10.4.5.4): "buffer" gives the
// ArrayBuffer, "byteOffset" / "byteLength" Numbers, any other
// string `undefined`. The operator then applies ToPrimitive / ToNumeric to
// that value (13.15.3, 13.5, 13.10.1, 13.4): an ArrayBuffer becomes
// "[object ArrayBuffer]" (NaN as a Number). The owner of the array stays the
// compiler's typed array; every result must equal node's.

const plane = new Uint8Array(0x100);
for (let i = 0; i < plane.length; i++) {
  plane[i] = (i * 7) & 0xff;
}

const keys: any[] = JSON.parse(
  '["buffer", "byteOffset", "byteLength", 5, "5", -1, "-1", 1.5, "1e1", "nope", null, true]',
);
keys.push(NaN, undefined, { valueOf() { return 7; }, toString() { return "9"; } });

function show(label: string, v: unknown): void {
  console.log(label, typeof v === "function" ? "function" : typeof v === "number" && Object.is(v, -0) ? "-0" : String(v));
}

function ops(k: any): void {
  const name = typeof k === "object" && k !== null ? "{obj}" : String(k);
  show(name + " +1", plane[k] + 1);
  show(name + " 1+", 1 + plane[k]);
  show(name + " -", plane[k] - 1);
  show(name + " *", plane[k] * 2);
  show(name + " /", plane[k] / 2);
  show(name + " %", plane[k] % 3);
  show(name + " **", plane[k] ** 2);
  show(name + " u+", +plane[k]);
  show(name + " u-", -plane[k]);
  // Bitwise operators: only under a number key (a string key is a separate,
  // known bug: handoff-talen.md).
  if (typeof k === "number") {
    show(name + " |", plane[k] | 0);
    show(name + " &", plane[k] & 0xf);
    show(name + " ^", plane[k] ^ 0xf);
    show(name + " <<", plane[k] << 1);
    show(name + " >>", plane[k] >> 1);
    show(name + " >>>", plane[k] >>> 1);
    show(name + " u~", ~plane[k]);
  }
  show(name + " <", plane[k] < 10);
  show(name + " <=", plane[k] <= 35);
  show(name + " >", plane[k] > 10);
  show(name + " >=", 35 >= plane[k]);
  // The other operand's own valueOf runs on that object, not on the read.
  const other = { valueOf() { return 3; } };
  show(name + " +obj", plane[k] + (other as any));
  show(name + " <obj", plane[k] < (other as any));
}

let sum = 0;
function hot(k: any): number {
  return plane[k] * 1;
}
for (const k of keys) {
  ops(k);
}
for (let r = 0; r < 4; r++) {
  for (let i = 0; i < 300; i++) {
    sum = (sum + hot(i) + hot(String(i & 0x1ff)) + hot(keys[i % keys.length])) | 0;
  }
}
console.log("sum", sum);

// Updates and compound assignments read the old value the same way; under
// a key that names no element they write an own property only where
// [[Set]] (10.4.5.5) allows one.
const upd = new Uint8Array(8);
for (const k of keys) {
  const name = typeof k === "object" && k !== null ? "{obj}" : String(k);
  try {
    show(name + " ++", upd[k]++);
    show(name + " +=", (upd[k] += 2));
    show(name + " |=", (upd[k] |= 1));
    show(name + " after", upd[k]);
  } catch (e) {
    console.log(name, "throws", (e as Error).constructor.name);
  }
}
console.log("upd", Array.from(upd).join(","));

// A detached buffer: element reads give `undefined`, the getters 0, and the
// operators see those.
const view = new Uint8Array([1, 2, 3, 4]);
for (const k of [0, "0", "buffer", "byteOffset", "byteLength"]) {
  show("live " + k, (view as any)[k] + 0);
}
const moved = view.buffer.transfer();
console.log("moved", moved.byteLength, view.length, view.byteLength);
for (const k of [0, "0", "buffer", "byteOffset", "byteLength"]) {
  show("detached " + k, (view as any)[k] + 0);
  show("detached+ " + k, (view as any)[k] + 1);
}
