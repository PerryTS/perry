// Atomics read-modify-write return values and modular conversion, every
// integer kind, compared against Node.
const show = (label: string, f: () => unknown) => {
  try {
    console.log(label, String(f()));
  } catch (e) {
    console.log(label, (e as Error).constructor.name);
  }
};

const i8 = new Int8Array(4);
const u8 = new Uint8Array(4);
const i16 = new Int16Array(4);
const u16 = new Uint16Array(4);
const i32 = new Int32Array(4);
const u32 = new Uint32Array(4);

show("store inf", () => Atomics.store(i32, 0, Infinity));
show("slot", () => i32[0]);
show("store -inf", () => Atomics.store(i32, 0, -Infinity));
show("store nan", () => Atomics.store(i32, 0, NaN));
show("store -0", () => Object.is(Atomics.store(i32, 0, -0), 0));
show("store i8 300", () => Atomics.store(i8, 0, 300));
show("slot", () => i8[0]);
show("store u8 -1.9", () => Atomics.store(u8, 0, -1.9));
show("slot", () => u8[0]);
show("store u32 2^32+5.5", () => Atomics.store(u32, 0, 2 ** 32 + 5.5));
show("slot", () => u32[0]);
show("store i32 1e20", () => Atomics.store(i32, 0, 1e20));
show("slot", () => i32[0]);
show("add i8 200", () => Atomics.add(i8, 1, 200));
show("add i8 200", () => Atomics.add(i8, 1, 200));
show("slot", () => i8[1]);
show("sub u16", () => Atomics.sub(u16, 1, 1));
show("slot", () => u16[1]);
show("add u32 max", () => Atomics.add(u32, 1, 2 ** 32 - 1));
show("add u32 -1", () => Atomics.add(u32, 1, -1));
show("slot", () => u32[1]);
show("and i16", () => Atomics.and(i16, 0, -1));
show("or i16", () => Atomics.or(i16, 0, 0x18000));
show("slot", () => i16[0]);
show("xor i16", () => Atomics.xor(i16, 0, 0xffff));
show("slot", () => i16[0]);
show("exchange u8 257", () => Atomics.exchange(u8, 2, 257));
show("slot", () => u8[2]);
u8[3] = 0;
show("cmpxchg u8 256", () => Atomics.compareExchange(u8, 3, 256, 5));
show("slot", () => u8[3]);
show("cmpxchg u8 5.9", () => Atomics.compareExchange(u8, 3, 5.9, 9));
show("slot", () => u8[3]);
i8[3] = -1;
show("cmpxchg i8 255", () => Atomics.compareExchange(i8, 3, 255, 7));
show("slot", () => i8[3]);

const bi = new BigInt64Array(2);
const bu = new BigUint64Array(2);
show("store bi 2^64+5", () => Atomics.store(bi, 0, 2n ** 64n + 5n));
show("slot", () => bi[0]);
show("store bi -1", () => Atomics.store(bi, 0, -1n));
show("add bi 2^63", () => Atomics.add(bi, 0, 2n ** 63n));
show("slot", () => bi[0]);
show("store bu -1", () => Atomics.store(bu, 0, -1n));
show("slot", () => bu[0]);
show("add bu 2", () => Atomics.add(bu, 0, 2n));
show("slot", () => bu[0]);
show("cmpxchg bu 2^64+1", () => Atomics.compareExchange(bu, 0, 2n ** 64n + 1n, 3n));
show("slot", () => bu[0]);
show("cmpxchg bi", () => Atomics.compareExchange(bi, 1, 0n, -5n));
show("slot", () => bi[1]);
show("bigint view, number", () => Atomics.add(bi, 0, 1 as any));
show("number view, bigint", () => Atomics.add(i32, 0, 1n as any));
show("float view", () => Atomics.load(new Float64Array(1) as any, 0));
show("range", () => Atomics.load(i32, 4));

// Views at a non-zero byte offset, over a shared and an ordinary buffer.
const sab = new SharedArrayBuffer(32);
const o = new Int16Array(sab, 6, 4);
show("sab offset", () => Atomics.add(o, 1, 5));
show("byte", () => new Uint8Array(sab)[8]);
const b8 = new BigUint64Array(sab, 8, 2);
show("sab big offset", () => Atomics.add(b8, 1, 7n));
show("byte", () => new Uint8Array(sab)[16]);
const ab = new ArrayBuffer(32);
const w = new Uint32Array(ab, 12, 2);
show("ab offset", () => Atomics.add(w, 1, 9));
show("byte", () => new Uint8Array(ab)[16]);

// A coercion that detaches, shrinks or resizes the buffer is revalidated
// after the value is converted (V8 throws TypeError for all of them).
const rab = new ArrayBuffer(16, { maxByteLength: 32 });
const tracking = new Int32Array(rab);
show("shrunk past index", () =>
  Atomics.add(tracking, 3, {
    valueOf() {
      rab.resize(8);
      return 1;
    },
  } as any),
);
show("store, shrunk to 0", () =>
  Atomics.store(tracking, 0, {
    valueOf() {
      rab.resize(0);
      return 1;
    },
  } as any),
);
show("load after shrink", () => Atomics.load(tracking, 0));
const fixedBuf = new ArrayBuffer(16, { maxByteLength: 32 });
const fixed = new Int32Array(fixedBuf, 0, 4);
show("fixed view out of bounds", () =>
  Atomics.compareExchange(fixed, 0, 0, {
    valueOf() {
      fixedBuf.resize(8);
      return 1;
    },
  } as any),
);
show("load oob view", () => Atomics.load(fixed, 0));
const gone = new ArrayBuffer(16);
const goneView = new Int32Array(gone);
show("detached by valueOf", () =>
  Atomics.add(goneView, 0, {
    valueOf() {
      gone.transfer();
      return 1;
    },
  } as any),
);
show("load detached", () => Atomics.load(goneView, 0));
show("load detached bad index", () => Atomics.load(goneView, 99));
