class Bytes extends Uint8Array {}
const source = new Bytes([4, 5, 6]);
const mapped = source.map(value => value + 1);
console.log(mapped instanceof Bytes, Object.getPrototypeOf(mapped) === Bytes.prototype);
console.log(mapped.length, mapped[0], mapped[2]);

class PlainResult extends Bytes {
  static get [Symbol.species]() { return Uint8Array; }
}
const plain = new PlainResult([7]).map(value => value * 2);
console.log(Object.getPrototypeOf(plain) === Uint8Array.prototype, plain[0]);

const fb = new Bytes([1, 2, 3, 4]);
console.log(fb.filter(v => v > 1) instanceof Bytes, fb.filter(v => v > 1).length);
