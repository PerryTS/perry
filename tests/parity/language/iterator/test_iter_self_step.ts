// R-ITER-SELF: a for-of over an object whose class defines both `next()` and
// `[Symbol.iterator]()` iterates through the method only; the value is never
// what the object's own `next()` returns (the runtime steps an object itself
// only when its `@@iterator` read finds `undefined`).
type Line = { data: Uint8Array; start: number };

class Lines {
  private pos = 0;
  private buf: Uint8Array;
  private width: number;
  constructor(buf: Uint8Array, width: number) {
    this.buf = buf;
    this.width = width;
  }

  next(): Line | null {
    if (this.pos + this.width > this.buf.length) return null;
    const start = this.pos;
    this.pos += this.width;
    return { data: this.buf.subarray(start, start + this.width), start };
  }

  [Symbol.iterator](): Iterator<Line> {
    return {
      next: (): IteratorResult<Line> => {
        const line = this.next();
        if (line === null) return { done: true, value: undefined };
        return { done: false, value: line };
      },
    };
  }
}

const buf = new Uint8Array(48);
for (let i = 0; i < buf.length; i++) buf[i] = (i * 7 + 3) & 0xff;

function rows(width: number): string {
  let total = 0;
  let count = 0;
  let prevLen = -1;
  let copy = new Uint8Array(0);
  for (const line of new Lines(buf, width)) {
    const lineLen = line.data.length;
    if (lineLen !== prevLen) {
      prevLen = lineLen;
      copy = new Uint8Array(lineLen);
    }
    for (let i = 0; i < lineLen; i++) copy[i] = line.data[i];
    for (let i = 0; i < lineLen; i++) total += copy[i] + line.start;
    count++;
  }
  return count + ":" + total;
}
console.log("rows", rows(6), rows(8), rows(48), rows(50));

// Spread and Array.from take the same protocol.
console.log("spread", [...new Lines(buf, 12)].map((l) => l.start).join(","));
console.log("from", Array.from(new Lines(buf, 16), (l) => l.data[0]).join(","));
