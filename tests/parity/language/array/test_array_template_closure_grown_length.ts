// A literal born in a function a callee grows: every closure made in that
// function reads the grown Array, through an alias, a default parameter, a
// nested or async closure, a callback or a store loop (rule R-OBS-BIRTH).
function mut(a: number[], n: number): void { for (let i = 0; i < n; i++) a.push(i); }
function arrow(): string { const a: number[] = []; mut(a, 50); const f = (): string => { const b = a; return String(b.length); }; return f(); }
function dflt(): string { const a: number[] = []; mut(a, 50); const f = (b: number[] = a): string => String(b.length); return f(); }
function nested(): string { const a: number[] = []; mut(a, 20); const f = (): string => { const g = (): number => { const b = a; return b.length; }; return String(g()); }; return f(); }
function elem(): string { const a: number[] = []; mut(a, 40); const f = (): string => { const b = a; return String(b[1] + b[39]); }; return f(); }
function store(): string { const a: number[] = []; mut(a, 100); const f = (): string => { const b = a; for (let i = 0; i < 100; i++) b[i] = i * 2; return b.length + ',' + b[99]; }; return f(); }
function cb(): string { const a: number[] = []; mut(a, 7); let out = ''; [1].forEach(() => { const b = a; out = String(b.length); }); return out; }
function kept(): string { const a: number[] = [1.5, 2.5, 3.5]; const f = (): string => { const b = a; return b.length + ',' + b[2]; }; return f(); }
async function asy(): Promise<string> { const a: number[] = []; mut(a, 9); const f = async (): Promise<string> => { const b = a; return String(b.length); }; return f(); }
console.log(arrow(), dflt(), nested(), elem(), store(), cb(), kept());
asy().then((s) => console.log(s));
