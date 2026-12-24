// 64-bit BigInt chains computed in registers: every observable value must
// match the exact BigInt semantics, including values that leave 64 bits
// before a wrap, signed wrapping, shifts, conversions and escapes.

function fnv(n: number): number {
  let h = 0xcbf29ce484222325n;
  for (let i = 0; i < n; i++) h = BigInt.asUintN(64, (h ^ BigInt(i & 255)) * 0x100000001b3n);
  return Number(h & 0xffffffn);
}

function fnvMasked(count: number): bigint {
  const P = 0x100000001b3n;
  let h = 0xcbf29ce484222325n;
  for (let i = 0; i < count; i++) h = ((h ^ BigInt(i & 255)) * P) & 0xffffffffffffffffn;
  return h;
}

function signedLcg(n: number): bigint {
  let s = -5n;
  for (let i = 0; i < n; i++) s = BigInt.asIntN(64, s * 0x5851f42d4c957f2dn + BigInt(i | 0));
  return s;
}

function shifts(): string {
  const a = -17n;
  const b = 0xffffffffffffffffn;
  return [
    a >> 1n, a >> 2n, a >> 70n, b >> 63n, b >> 64n, b >> 1000n,
    BigInt.asUintN(64, a << 3n), BigInt.asIntN(64, b << 63n),
    BigInt.asUintN(8, b), BigInt.asIntN(8, b), BigInt.asIntN(1, 1n), BigInt.asUintN(0, b),
    BigInt.asIntN(64, 0x8000000000000000n), BigInt.asUintN(64, -1n), BigInt.asUintN(63, -1n),
  ].join(",");
}

function compares(x: bigint): string {
  const u = 0xffffffffffffffffn;
  const a = BigInt.asUintN(64, x * 3n);
  const b = BigInt.asIntN(64, x * 3n);
  return [a < u, a === u, b < 0n, b > -1n, a == 5n, b !== 5n, a >= 0n, Number(a), Number(b)].join(",");
}

function exactBeforeWrap(): string {
  const a = 0xffffffffffffffffn;
  const h = BigInt.asUintN(64, a * 7n);
  const exact = h * 0xffffffffn; // past 64 bits: stays exact
  const unwrapped = a * a + 1n;
  return [exact, unwrapped, BigInt.asUintN(64, unwrapped), BigInt.asIntN(64, unwrapped)].join(",");
}

function conversions(): string {
  let h = BigInt.asUintN(64, 0x1234n * 0x56789n);
  const parts: string[] = [typeof h, String(h), `${h}`, h.toString(16), String(h === 0x1234n * 0x56789n)];
  try {
    JSON.stringify({ h });
  } catch (e) {
    parts.push((e as Error).name);
  }
  parts.push(String(Number(0xfffffffffffff801n)), String(Number(BigInt.asIntN(64, 0xfffffffffffff801n))));
  return parts.join(",");
}

function errors(): string {
  const out: string[] = [];
  let h = BigInt.asUintN(64, 5n * 3n);
  const zero = BigInt.asUintN(64, 0n * h);
  try {
    out.push(String(h / zero));
  } catch (e) {
    out.push((e as Error).name + ":" + (e as Error).message);
  }
  try {
    out.push(String(h % zero));
  } catch (e) {
    out.push((e as Error).name);
  }
  out.push(String(-7n / 2n), String(-7n % 2n), String(BigInt.asIntN(64, -7n * h) / 4n));
  const n: any = 1;
  try {
    out.push(String(h + n));
  } catch (e) {
    out.push((e as Error).name + ":" + (e as Error).message);
  }
  return out.join(",");
}

function typedArrays(): string {
  const s = new BigInt64Array(4);
  const u = new BigUint64Array(4);
  let h = 0x9e3779b97f4a7c15n;
  for (let i = 0; i < 4; i++) {
    h = BigInt.asUintN(64, h * 0xbf58476d1ce4e5b9n + BigInt(i));
    s[i] = h;
    u[i] = h;
  }
  let acc = 0n;
  for (let i = 0; i < 4; i++) acc = BigInt.asUintN(64, acc ^ (s[i] * 3n) ^ u[i]);
  const out = [String(acc), String(s[1]), String(u[1]), String(s[0] >> 3n), String(u[0] >> 60n)];
  try {
    acc = BigInt.asUintN(64, acc ^ u[i8()]);
  } catch (e) {
    out.push((e as Error).name + ":" + (e as Error).message);
  }
  try {
    acc = BigInt.asUintN(64, u[i8()]);
  } catch (e) {
    out.push((e as Error).name + ":" + (e as Error).message);
  }
  try {
    // `undefined ^ undefined` is the Number 0: ToBigInt throws, not the xor.
    acc = BigInt.asUintN(8, u[i8()] ^ u[i8()]);
  } catch (e) {
    out.push((e as Error).name + ":" + (e as Error).message);
  }
  const dv = new DataView(new ArrayBuffer(16));
  dv.setBigUint64(0, h, true);
  dv.setBigInt64(8, -h, false);
  out.push(String(BigInt.asUintN(64, dv.getBigUint64(0, true) ^ dv.getBigInt64(8, false))));
  return out.join(",");
}

function i8(): number {
  return 8;
}

function captured(): string {
  let h = 1n;
  const bump = () => {
    h = BigInt.asUintN(64, h * 0x100000001b3n);
  };
  for (let i = 0; i < 5; i++) bump();
  return String(h);
}

async function acrossAwait(): Promise<string> {
  let h = 7n;
  for (let i = 0; i < 3; i++) {
    h = BigInt.asUintN(64, h * 0xffffffffffn);
    await null;
  }
  return String(h);
}

function* generated(): Generator<bigint> {
  let h = 3n;
  for (let i = 0; i < 3; i++) {
    h = BigInt.asIntN(64, h * -0x7fffffffffn);
    yield h;
  }
}

function inTry(n: number): string {
  let h = 11n;
  try {
    for (let i = 0; i < n; i++) {
      h = BigInt.asUintN(64, h * 0x5bd1e995n);
      if (i === 2) throw new Error("stop");
    }
  } catch (e) {
    return String(h) + ":" + (e as Error).message;
  }
  return String(h);
}

function retyped(flag: boolean): string {
  let v: any = BigInt.asUintN(64, 9n * 9n);
  if (flag) v = "text";
  return typeof v + ":" + String(v);
}

function hoisted(flag: boolean): string {
  const before = String(typeof x);
  if (flag) {
    var x = BigInt.asUintN(64, 2n * 3n);
  }
  return before + ":" + String(x);
}

function numberRounding(): string {
  const vals = [0xffffffffffffffffn, 0x20000000000001n, 0x20000000000003n, 0x7ffffffffffffdffn, 0x7ffffffffffffe00n];
  const out: string[] = [];
  for (const v of vals) {
    const u = BigInt.asUintN(64, v * 1n);
    const s = BigInt.asIntN(64, -v);
    out.push(String(Number(u)), String(Number(s)));
  }
  return out.join(",");
}

console.log(fnv(1000), fnvMasked(1000), signedLcg(1000));
console.log(shifts());
console.log(compares(5n), compares(-0x7fffffffffffffffn));
console.log(exactBeforeWrap());
console.log(conversions());
console.log(errors());
console.log(typedArrays());
console.log(captured(), inTry(10), retyped(false), retyped(true), hoisted(true), hoisted(false));
console.log([...generated()].join(","));
console.log(numberRounding());
acrossAwait().then((s) => console.log(s));
