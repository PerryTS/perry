// The byte writer shape: class fields are undefined before the constructor
// stores them, so `capacity` and `buf` hold undefined beside their values.
class Writer {
  private buf: Uint8Array;
  private pos = 0;
  private capacity: number;
  private acc = 0;
  private bits = 0;
  constructor(hint: number) {
    this.capacity = Math.max(hint, 4);
    this.buf = new Uint8Array(this.capacity);
  }
  private ensure(n: number): void {
    if (this.pos + n <= this.capacity) return;
    let c = this.capacity;
    while (c < this.pos + n) c *= 2;
    const next = new Uint8Array(c);
    next.set(this.buf.subarray(0, this.pos));
    this.buf = next;
    this.capacity = c;
  }
  reserve(n: number): void {
    let c = this.capacity;
    if (c < n) c = n;
    const next = new Uint8Array(c);
    next.set(this.buf);
    this.buf = next;
    this.capacity = c;
  }
  writeAll(words: number[], bits: number): void {
    this.ensure((words.length * bits >> 3) + 8);
    const out = this.buf;
    let pos = this.pos;
    let acc = this.acc;
    let n = this.bits;
    for (let i = 0; i < words.length; i++) {
      acc |= words[i] << n;
      n += bits;
      while (n >= 8) {
        out[pos++] = acc;
        acc >>>= 8;
        n -= 8;
      }
    }
    out[pos] = acc;
    this.pos = pos;
    this.acc = acc;
    this.bits = n;
  }
  finish(): Uint8Array {
    if (this.bits > 0) {
      this.ensure(1);
      this.buf[this.pos++] = this.acc;
    }
    return this.buf.subarray(0, this.pos);
  }
}
const w = new Writer(0);
const words: number[] = [];
for (let i = 0; i < 400; i++) words.push((i * 37) & 0x1ff);
w.writeAll(words, 9);
w.reserve(700);
w.writeAll(words, 9);
const r = w.finish();
let h = 0;
for (let i = 0; i < r.length; i++) h = (h * 31 + r[i]) >>> 0;
console.log(r.length, h, r[0], r[r.length - 1], r[r.length]);
