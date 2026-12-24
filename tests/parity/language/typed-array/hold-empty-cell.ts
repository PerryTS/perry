// Loops over a typed array binding that holds no typed array at the loop entry:
// not yet initialized, still undefined, or detached between two passes. No store
// may go anywhere, and the error or the value is the one of a single access.
const out: string[] = [];
function attempt(l: string, f: () => unknown): void { try { out.push(l + " " + String(f())); } catch (e) { out.push(l + " " + (e as Error).name); } }
function fillC(n: number): number { let s = 0; for (let r = 0; r < n; r++) for (let i = 0; i < 4; i++) { C[i] = r + i; s += C[i]; } return s; }
function fillL(n: number): number { let s = 0; for (let r = 0; r < n; r++) for (let i = 0; i < 4; i++) { L[i] = r + i; s += L[i]; } return s; }
function fillV(n: number): number { let s = 0; for (let r = 0; r < n; r++) for (let i = 0; i < 4; i++) { V[i] = r + i; s += V[i]; } return s; }
function fillB(n: number): number { let s = 0; for (let r = 0; r < n; r++) for (let i = 0; i < 4; i++) { B[i] = r + i; s += B[i]; } return s; }
function step(x: number): number { return x > 1e9 ? Number(String(x)) : x; }
function callIn(n: number): number { let s = 0; for (let r = 0; r < n; r++) for (let i = 0; i < 4; i++) { C[i] = step(r + i); s += step(C[i]); } return s; }
attempt("early const", () => fillC(3)); attempt("early let", () => fillL(3)); attempt("early var", () => fillV(3)); attempt("early buf", () => fillB(3)); attempt("early call", () => callIn(3));
const C = new Uint32Array(4); let L = new Float64Array(4); var V = new Int16Array(4); const B = Buffer.alloc(4);
attempt("const", () => fillC(3)); attempt("let", () => fillL(3)); attempt("var", () => fillV(3)); attempt("buf", () => fillB(3)); attempt("call", () => callIn(3));
function det(n: number, when: number): string { const t = new Uint32Array(4); let s = 0; for (let r = 0; r < n; r++) { if (r === when) structuredClone(t.buffer, { transfer: [t.buffer] }); for (let i = 0; i < 4; i++) { t[i] = r + i; s += t[i] === undefined ? 1000 : t[i]; } } return s + " " + t.length; }
attempt("detach", () => det(4, 2)); attempt("no detach", () => det(4, 9)); attempt("first", () => det(4, 0));
console.log(out.join("\n"));
