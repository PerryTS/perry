// R-TA-STORE-LANE: an element store whose value is an i32 chain stores the
// element from the lane. Every conversion edge of ToUint8 / ToInt8 / ToUint16 /
// ToInt32 / ToUint32 / ToUint8Clamp, values from other typed arrays' reads.
function show(label: string, a: ArrayLike<number>): void {
  const parts: string[] = [];
  for (let i = 0; i < a.length; i++) parts.push(String(a[i]));
  console.log(label + ": " + parts.join(","));
}

function edges(): void {
  const src = [NaN, -0, 255.5, 256, -1, Infinity, -Infinity, 0.5, 1.5, 2.5, 254.5, 255, 4294967295, -2147483649, 1e300, undefined as any];
  const u8 = new Uint8Array(src.length);
  const c8 = new Uint8ClampedArray(src.length);
  const i8 = new Int8Array(src.length);
  const u16 = new Uint16Array(src.length);
  const i32 = new Int32Array(src.length);
  const u32 = new Uint32Array(src.length);
  for (let i = 0; i < src.length; i++) {
    const v = src[i];
    u8[i] = v; c8[i] = v; i8[i] = v; u16[i] = v; i32[i] = v; u32[i] = v;
  }
  show("u8 plain", u8); show("c8 plain", c8); show("i8 plain", i8);
  show("u16 plain", u16); show("i32 plain", i32); show("u32 plain", u32);
}

function fromReads(): void {
  const n = 12;
  const s16 = new Int16Array(n);
  const b = new Uint8Array(n);
  const w = new Int32Array(n);
  for (let i = 0; i < n; i++) { s16[i] = (i * 7919) % 1000 - 500; b[i] = (i * 37) & 255; w[i] = (i * 2654435761) | 0; }
  const u8 = new Uint8Array(n);
  const c8 = new Uint8ClampedArray(n);
  const i8 = new Int8Array(n);
  const u32 = new Uint32Array(n);
  for (let i = 0; i < n; i++) {
    u8[i] = s16[i];
    c8[i] = s16[i];
    i8[i] = b[i] + 100;
    u32[i] = w[i];
  }
  show("u8<-i16", u8); show("c8<-i16", c8); show("i8<-u8+100", i8); show("u32<-i32", u32);
  for (let i = 0; i < n; i++) {
    u8[i] = (s16[i] * 3) | 0;
    c8[i] = b[i] - 128 + s16[i];
    i8[i] = b[i] ^ 0x5a;
    u32[i] = w[i] >>> 3;
  }
  show("u8<-chain", u8); show("c8<-chain", c8); show("i8<-xor", i8); show("u32<-ushr", u32);
  for (let i = 0; i < n; i++) {
    c8[i] = w[i] | 0;           // a full int32: Uint8Clamp of the value, not of a wrap
    u8[i] = Math.imul(w[i], 31);
    i8[i] = (w[i] & 0xffff) * 3;
  }
  show("c8<-i32", c8); show("u8<-imul", u8); show("i8<-mul", i8);
}

// Out-of-bounds reads give undefined: ToNumber is NaN, every kind stores 0;
// with arithmetic the value is NaN too.
function outOfBounds(): void {
  const src = new Uint8Array(4);
  for (let i = 0; i < 4; i++) src[i] = 200 + i;
  const u8 = new Uint8Array(8).fill(9);
  const c8 = new Uint8ClampedArray(8).fill(9);
  for (let i = 0; i < 8; i++) {
    u8[i] = src[i];
    c8[i] = src[i];
  }
  show("u8<-oob", u8); show("c8<-oob", c8);
  for (let i = 0; i < 8; i++) {
    u8[i] = src[i] + 1;
    c8[i] = src[i] + 60;
  }
  show("u8<-oob+1", u8); show("c8<-oob+60", c8);
  for (let i = 0; i < 8; i++) {
    u8[i] = src[i] | 0;
    c8[i] = (src[i] | 0) + 1;
  }
  show("u8<-oob|0", u8); show("c8<-(oob|0)+1", c8);
}

// The jpeg shape: vars shared between switch arms, one arm copies bytes, the
// other stores clamped doubles.
function shared(mode: number): void {
  const n = 6;
  const data = new Uint8Array(n * 3);
  for (let k = 0; k < data.length; k++) data[k] = (k * 53) & 255;
  const out = new Uint8Array(n * 4);
  const outc = new Uint8ClampedArray(n * 4);
  var i = 0, j = 0, x, R, G, B;
  switch (mode) {
    case 3:
      for (x = 0; x < n; x++) {
        R = data[i++]; G = data[i++]; B = data[i++];
        out[j] = R; outc[j++] = R;
        out[j] = G; outc[j++] = G;
        out[j] = B; outc[j++] = B;
        out[j] = 255; outc[j++] = 255;
      }
      break;
    case 4:
      for (x = 0; x < n; x++) {
        R = 255 - (data[i++] * 1.37 + 0.5);
        G = 255 - data[i++] / 3;
        B = data[i++] * 2.5 - 100;
        out[j] = R; outc[j++] = R;
        out[j] = G; outc[j++] = G;
        out[j] = B; outc[j++] = B;
        out[j] = 255; outc[j++] = 255;
      }
      break;
  }
  show("shared" + mode + " u8", out); show("shared" + mode + " c8", outc);
}

// The assignment's own value is the value, not the stored element.
function assignmentValue(): void {
  const s = new Int16Array([300, -5, 70]);
  const u8 = new Uint8Array(3);
  const c8 = new Uint8ClampedArray(3);
  const seen: number[] = [];
  for (let i = 0; i < 3; i++) {
    seen.push(u8[i] = s[i] + 1);
    seen.push(c8[i] = s[i] * 2);
    const t = (u8[i] = s[i] | 0);
    seen.push(t);
  }
  console.log("assign: " + seen.join(",") + " / " + Array.from(u8).join(",") + " / " + Array.from(c8).join(","));
}

// A key that is not an index, a detached owner and an out-of-bounds store take
// the runtime exit: nothing is stored.
function exits(): void {
  const b = new Uint8Array(4);
  const s = new Int32Array([1000, 2000, 3000, 4000]);
  for (let i = 0; i < 6; i++) b[i] = s[i & 3] + 7;
  for (let i = 0; i < 4; i++) b[i + 0.5] = s[i] | 0;
  b[-1] = s[0] | 0;
  show("exits", b);
  const buf = new ArrayBuffer(8);
  const v = new Uint8Array(buf);
  (buf as any).transfer?.();
  for (let i = 0; i < 2; i++) v[i] = s[i] | 0;
  console.log("detached len " + v.length + " v0 " + v[0]);
}

edges();
fromReads();
outOfBounds();
shared(3);
shared(4);
assignmentValue();
exits();
