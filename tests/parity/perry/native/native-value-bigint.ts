// `u64` and `i64` are bigints: converted, in records and across copies.
import { i64, u32, u64, usize, sizeof, type pod } from "perry/native";

type Event = pod<{ id: u32; sequence: u64; delta: i64 }>;

function attempt(name: string, run: () => unknown): void {
  try {
    console.log(name, String(run()));
  } catch (error) {
    console.log(name, (error as Error).name);
  }
}

console.log(typeof u64(5), u64(5) + 1n, i64(-5) * 2n, typeof usize(5));
console.log(u64(2n ** 64n - 1n), i64(-(2n ** 63n)), u64(9_007_199_254_740_991));
attempt("too large", () => u64(2n ** 64n));
attempt("negative", () => u64(-1n));
attempt("negative number", () => u64(-1));
attempt("above i64", () => i64(2n ** 63n));
attempt("fraction", () => i64(1.5));
attempt("unsafe number", () => u64(2 ** 53));
attempt("string", () => u64("1" as any));

const event: Event = { id: u32(7), sequence: u64(2n ** 64n - 1n), delta: i64(-3n) };
console.log(sizeof<Event>(), typeof event.sequence, event.sequence, event.delta);
event.sequence = event.sequence - 1n;
event.delta = -(2n ** 63n);
console.log(event.sequence, event.delta, event.id);

const literal: Event = { id: 1, sequence: 18446744073709551615n, delta: -1n };
console.log(literal.sequence === 2n ** 64n - 1n, literal.delta < 0n);

// A record that becomes an object keeps its values.
const values = Object.values(event).map(String);
console.log(values.join(" "));

function bump(copy: Event): u64 {
  copy.sequence = copy.sequence - 10n;
  return copy.sequence;
}
console.log(bump(event), event.sequence);

let sum = 0n;
for (let i = 0; i < 20_000; i++) {
  event.sequence = u64(i);
  sum += event.sequence;
}
console.log(sum);
