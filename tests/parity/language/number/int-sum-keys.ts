// INTSUM1 R-EXACT-SUM, keys: an element key that is an exact integer sum past
// int32 (bitwise and `>>>` leaves) takes one unsigned i64 bounds test; every
// miss reaches the generic path with the exact Number. Typed arrays and an
// Array with property keys "-1", "2147483648", "4294967295", "4294967296".
function keys(b: number, m: number, neg: number): string[] {
  const u = new Uint8Array(16);
  const a: any = [];
  for (let i = 0; i < 16; i++) {
    u[i] = i + 1;
    a.push(i * 10);
  }
  a["-1"] = "neg";
  a["-4"] = "neg4";
  a["2147483648"] = "p31";
  a["4294967295"] = "max";
  a["4294967296"] = "p32";
  const out: string[] = [];
  for (let i = 0; i < 8; i++) {
    // (b << 1) = 2^31 - 4 .. : the sum crosses 2^31.
    const k = (b << 1) + i;
    out.push(String(u[(b << 1) + i]), String(a[(b << 1) + i]), String(k));
    u[(b << 1) + i] = 99;
  }
  for (let i = 0; i < 8; i++) {
    // negative to positive
    out.push(String(u[(neg << 2) + i]), String(a[(neg << 2) + i]));
    u[(neg << 2) + i] = 200 + i;
    a[(neg << 2) + i] = "w" + i;
  }
  for (let i = 0; i < 3; i++) {
    // (m >>> 0) = 2^32 - 2: keys 2^32 - 1, 2^32, 2^32 + 1
    out.push(String(u[(m >>> 0) + 1 + i]), String(a[(m >>> 0) + 1 + i]));
    u[(m >>> 0) + 1 + i] = 1;
  }
  // a sum with a positive literal factor
  for (let j = 0; j < 3; j++) out.push(String(u[(b << 1) * 1 + j * 2 - 2147483640]));
  out.push(Array.from(u).join(","), String(a.length), String(a[-1]), String(a[-4]));
  return out;
}
console.log(keys(1073741822, -2, -1).join(" "));
const holder: Record<string, number> = { x: 1 };
let log = "";
const o = { valueOf() { log += "o"; return 3; } };
const p = { valueOf() { log += "p"; return 4; } };
const t = new Int16Array(32);
t[((o as any) << 1) + ((p as any) << 1)] = 7;
console.log(log, t[14], holder.x);
