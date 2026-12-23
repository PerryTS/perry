// `const` bindings computed from other number constants, read in functions
// and loops: the value is the one the arithmetic gives, bit for bit.
const WORDS = 1024;
const CAP = (WORDS - 6) / 2;
const HALF = CAP >>> 1;
const THIRD = WORDS / 3;
const NEG = -CAP;
const NEG_ZERO = -(WORDS - 1024);
const ZERO_TIMES = NEG * (WORDS - 1024);
const INF = WORDS / (CAP - 509);
const NAN = (WORDS - 1024) / (WORDS - 1024);
const WRAP = (WORDS * 4194304) | 0;
const WRAP_U = (WORDS * 4194304 - 1) >>> 0;
const SHIFT = WORDS << 37;
const SHIFT_NEG = NEG >> -30;
const MASK = ~WORDS & 65535;
const REM = -CAP % 10;
const BIG = WORDS * 9007199254740991;
const PAST = 9007199254740991 + 2;
const TENTH = 0.1 + 0.2;
const XOR = CAP ^ 0xffffffff;
const HUGE = 1e308 * 10;
const TO32 = 1e20 | 0;
let changed = WORDS * 2;
const FROM_LET = changed + 1;
const TEXT = WORDS + "px";
const MIXED = "a" + CAP;

function show(v: unknown): string {
  return Object.is(v, -0) ? "-0" : typeof v + ":" + String(v);
}
function all(): string[] {
  return [
    CAP, HALF, THIRD, NEG, NEG_ZERO, ZERO_TIMES, INF, NAN, WRAP, WRAP_U,
    SHIFT, SHIFT_NEG, MASK, REM, BIG, PAST, TENTH, XOR, HUGE, TO32, FROM_LET,
    TEXT, MIXED,
  ].map(show);
}
console.log(all().join("\n"));

function fill(a: Uint32Array, n: number): number {
  let kept = 0;
  for (let i = 0; i < n; i++) {
    if (kept >= CAP) kept -= HALF;
    a[(i * HALF) & (WORDS - 1)] = kept++;
  }
  return kept;
}
const a = new Uint32Array(WORDS);
console.log(fill(a, 5000), a.slice(0, 12).join());

// Read before its initializer ran.
function early(): number {
  return LATE;
}
try {
  console.log(early());
} catch (e) {
  console.log((e as Error).name);
}
const LATE = CAP * 2;
console.log(early());

// A local of the same name, and a binding that changes.
function shadow(CAP: number): number {
  return CAP + HALF;
}
changed = 7;
console.log(shadow(1), changed + CAP, FROM_LET);
