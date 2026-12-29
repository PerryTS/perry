// A read before the start or past the end of a string or an array inside a
// loop over its length gives NaN or undefined, whatever tests the result.
const texts = ["abc", "中文字", "é", "a😀", "", "a longer text of more than a few characters"];

function minusOne(s: string) { let r = 0; for (let i = 0; i < s.length; i++) { const v = s.charCodeAt(i - 1); if (v !== v) r++; } return r; }
function minusOneAlias(s: string) { let r = 0; const n = s.length; for (let i = 0; i < n; i++) { const v = s.charCodeAt(i - 1); if (v !== v) r++; } return r; }
function minusTwo(s: string) { let r = 0; for (let i = 0; i < s.length; i++) { const v = s.charCodeAt(i - 2); if (v !== v) r++; } return r; }
function derived(s: string) { let r = 0; for (let i = 0; i < s.length; i++) { const j = i - 1; const v = s.charCodeAt(j); if (v !== v) r++; } return r; }
function falling(s: string) { let r = 0; for (let i = 0; i < s.length; i++) { let j = i; j--; const v = s.charCodeAt(j); if (v !== v) r++; } return r; }
function walkBack(s: string) { let r = 0; for (let i = 0; i < s.length; i++) { let j = i; while (j > -2) { const v = s.charCodeAt(j); if (v !== v) r++; j--; } } return r; }
function zero(s: string) { let r = 0; for (let i = 0; i < s.length; i++) { const v = s.charCodeAt(i - 1); if (v === 0) r++; } return r; }
function assigned(s: string) { let r = 0, v = 1; for (let i = 0; i < s.length; i++) { v = s.charCodeAt(i - 1); if (v !== v) r++; } return r + ":" + v; }
function printed(s: string) { const out: string[] = []; for (let i = 0; i < s.length; i++) { const v = s.charCodeAt(i - 1); out.push(String(v), String(v + 1), String(v | 0), typeof v); } return out.slice(0, 8).join(); }
function whileLoop(s: string) { let r = 0, i = 0; while (i < s.length) { const v = s.charCodeAt(i - 1); if (v !== v) r++; i++; } return r; }
function pastEnd(s: string) { let r = 0; for (let i = 0; i < s.length; i++) { const v = s.charCodeAt(i + 1); if (v !== v) r++; } return r; }
function inRange(s: string) { let h = 0; for (let i = 0; i < s.length; i++) { const v = s.charCodeAt(i); if (v !== v) h = -1; h = (h * 31 + v) | 0; } return h; }
function codePoint(s: string) { let r = 0; for (let i = 0; i < s.length; i++) { const v = s.codePointAt(i - 1); if (v === undefined) r++; } return r; }
function codePointSelf(s: string) { let r = 0; for (let i = 0; i < s.length; i++) { const v = s.codePointAt(i - 1)! + 0; if (v !== v) r++; } return r; }
function index(s: string) { let r = 0; for (let i = 0; i < s.length; i++) { const v = s[i - 1]; if (v === undefined) r++; } return r; }
function charAt(s: string) { let r = 0; for (let i = 0; i < s.length; i++) { const v = s.charAt(i - 1); if (v === "") r++; } return r; }
function at(s: string) { let r = 0; for (let i = 0; i < s.length; i++) { const v = s.at(i - s.length - 1); if (v === undefined) r++; } return r; }
for (const s of texts) {
  console.log(minusOne(s), minusOneAlias(s), minusTwo(s), derived(s), falling(s), walkBack(s), zero(s), assigned(s), whileLoop(s), pastEnd(s));
  console.log(printed(s), inRange(s), codePoint(s), codePointSelf(s), index(s), charAt(s), at(s));
}

function numbers(a: number[]) { let r = 0; for (let i = 0; i < a.length; i++) { const v = a[i - 1]; if (v === undefined) r++; const w = +v; if (w !== w) r += 10; } return r; }
function numbersAhead(a: number[]) { let r = 0; for (let i = 0; i < a.length; i++) { const v = a[i + 1]; if (v === undefined) r++; const w = v * 1; if (w !== w) r += 10; } return r; }
function numbersDerived(a: number[]) { let r = 0; for (let i = 0; i < a.length; i++) { let j = i; j--; const v = a[j]; if (v === undefined) r++; const w = v - 0; if (w !== w) r += 10; } return r; }
function numbersAt(a: number[]) { let r = 0; for (let i = 0; i < a.length; i++) { const v = a.at(i - a.length - 1); if (v === undefined) r++; const w = v! - 0; if (w !== w) r += 10; } return r; }
function bytes(a: Uint8Array) { let r = 0; for (let i = 0; i < a.length; i++) { const v = a[i - 1]; if (v === undefined) r++; const w = +v; if (w !== w) r += 10; } return r; }
function bytesAhead(a: Uint8Array) { let r = 0; for (let i = 0; i < a.length; i++) { const v = a[i + 1]; if (v === undefined) r++; const w = v * 1; if (w !== w) r += 10; } return r; }
function ints(a: Int32Array) { let r = 0; for (let i = 0; i < a.length; i++) { const j = i - 1; const v = a[j]; if (v === undefined) r++; const w = v - 0; if (w !== w) r += 10; } return r; }
function floats(a: Float64Array) { let r = 0; for (let i = 0; i < a.length; i++) { const v = a[i - 1]; if (v === undefined) r++; const w = v * 2; if (w !== w) r += 10; if (a[i] !== a[i]) r += 100; } return r; }
function bytesAt(a: Uint8Array) { let r = 0; for (let i = 0; i < a.length; i++) { const v = a.at(i - a.length - 1); if (v === undefined) r++; const w = v! - 0; if (w !== w) r += 10; } return r; }
for (const list of [[1, 2, 3], [7], [], [0.5, NaN, -0]]) {
  console.log(numbers(list), numbersAhead(list), numbersDerived(list), numbersAt(list));
  console.log(bytes(Uint8Array.from(list)), bytesAhead(Uint8Array.from(list)), ints(Int32Array.from(list)), floats(Float64Array.from(list)), bytesAt(Uint8Array.from(list)));
}
