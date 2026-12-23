// `Math.min` and `Math.max` compare values, not low 32 bits, also when a bitwise
// operator takes the result.
const [max, min, one, neg] = ["2147483647", "-2147483648", "1", "-1"].map(Number);
const a = new Int32Array([max, max]), w = new Uint32Array([4294967295]);
const T: Record<string, () => unknown> = {
  sumOr: () => Math.min((max | 0) + 1, one | 0) | 0,
  sumShift: () => Math.min((max | 0) + 1, 5) << 1,
  maxOr: () => Math.max((max | 0) + 1, one | 0) | 0,
  productOr: () => Math.min((max | 0) * 3, 7) | 0,
  differenceOr: () => Math.max((min | 0) - 1, -5) | 0,
  absOr: () => Math.abs((max | 0) + 1) >> 1,
  absSmall: () => Math.abs(min | 0) >>> 1,
  nested: () => Math.min(Math.max((max | 0) + 1, 3), 9) | 0,
  conditional: () => Math.min(one > 0 ? (max | 0) + 1 : 3, 9) | 0,
  imulArg: () => Math.imul(Math.min((max | 0) + 1, 9), 3),
  plusZero: () => (Math.min((max | 0) + 1, 9) + 1) | 0,
  elements: () => Math.min(a[0] + a[1], 9) | 0,
  unsignedElement: () => Math.min(w[0], 9) | 0,
  unsignedShift: () => Math.min(neg >>> 0, 9) | 0,
  notArg: () => ~Math.min((max | 0) + 1, 9),
};
for (const [k, f] of Object.entries(T)) console.log(k, f());
function local() { const x = max | 0; return [Math.min(x + 1, 5) | 0, Math.min(x, 5) | 0, Math.max(x + 1, 5) >> 1]; }
function unsignedLocal() { let u = neg >>> 0; u = (u ^ 1) >>> 0; const m = Math.min(u, 5) | 0; let k = Math.max(u, 5) | 0; k = k | 0; return [m, k, Math.min(u, 9) | 0]; }
function unsignedConst() { const u = neg >>> 0; return [Math.min(u, 5) | 0, Math.max(u, 5) >>> 0]; }
function counter() { let s = 0; for (let i = 0; i < 3; i++) s = Math.min(s + max, 10) | 0; return s; }
function letInit(y: number) { const x = y | 0; const m = Math.min(x + 1, 5); let c = Math.max(x + 1, 3); c++; return [m, c]; }
function index(y: number) { const t = [5, 6, 7]; const x = y | 0; return [t[Math.min(x + 1, 2)], t[Math.min(x + 1, 2) | 0]]; }
function store(y: number) { const t = new Int32Array(2); const x = y | 0; t[0] = Math.min(x + 1, 5); t[1] = Math.max(x + 1, 5); return t.join(); }
function grown(y: number) { let s = y | 0; s += 1; s += 1; return [Math.min(s, 4) | 0, Math.max(s, 4) | 0]; }
function compare(y: number) { const x = y | 0; return [Math.min(x + 1, 5) < 0, Math.max(x + 1, 5) === 5]; }
function select(y: number, c: boolean) { const x = y | 0; return Math.min(c ? x + 1 : x, 5) | 0; }
console.log(local(), unsignedLocal(), unsignedConst(), counter());
console.log(letInit(max), index(max), store(max), grown(max), compare(max), select(max, true));
export {};
