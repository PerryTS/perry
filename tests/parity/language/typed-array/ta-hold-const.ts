// R-TA-HOLD for a `const` local (`const buf = out.buf`): held like a
// parameter while a loop runs (length + base), recomputed after every call
// that may detach it (detached: length 0, every store ignored, every read
// undefined). A const declared inside the loop rebinds it per iteration and
// is not held across iterations.
function mkBox(n: number) {
  return { buf: new Uint8Array(n), len: 0 };
}
type Box = ReturnType<typeof mkBox>;
function fill(src: Uint8Array, box: Box, bpp: number): number {
  const buf: Uint8Array = box.buf;
  let p = box.len;
  for (let i = bpp; i < src.length; i++) buf[p++] = src[i] - src[i - bpp];
  box.len = p;
  return p;
}
let fired = 0;
let victim: Box = mkBox(1);
// Runs inside the runtime's ToNumber call of the live loop (`+p`): detaches
// the held buffer, so the hold's refresh after that call must see length 0.
const poke: any = {
  valueOf(): number {
    if (!fired) {
      fired = 1;
      victim.buf.buffer.transfer();
    }
    return 1;
  },
};
function fillDetach(src: Uint8Array, box: Box, p: any): number {
  const buf: Uint8Array = box.buf;
  let s = 0;
  for (let i = 1; i < src.length; i++) {
    const v = i === 9 ? +p : 0;
    buf[i] = src[i] + src[i - 1] + v;
    s = (s * 31 + (buf[i] === undefined ? 7 : buf[i])) | 0;
  }
  return s + buf.length;
}
function rows(src: Uint8Array, boxes: Box[]): number {
  let s = 0;
  for (let r = 0; r < boxes.length; r++) {
    const buf: Uint8Array = boxes[r].buf; // rebound every iteration
    for (let i = 1; i < src.length; i++) buf[i] = src[i] - src[i - 1] + r;
    for (let i = 0; i < buf.length; i++) s = (s * 31 + buf[i]) | 0;
  }
  return s;
}
function sum(a: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < a.length; i++) s = (s * 31 + a[i]) | 0;
  return s;
}
const src = new Uint8Array(40);
for (let i = 0; i < 40; i++) src[i] = (i * 37 + 5) & 255;
const box = mkBox(100);
console.log('fill', fill(src, box, 3), fill(src, box, 4), sum(box.buf));
const b2 = mkBox(40);
victim = b2;
console.log('detach', fillDetach(src, b2, poke), b2.buf.length);
const boxes = [mkBox(40), mkBox(20), mkBox(40)];
console.log('rows', rows(src, boxes));
