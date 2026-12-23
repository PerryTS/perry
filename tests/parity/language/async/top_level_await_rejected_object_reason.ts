// A rejected top-level await with an object reason, used after allocation.
function rej(): Promise<number> { return new Promise((_r, j) => setTimeout(() => j({ code: 42, s: "why" }), 1)); }
await 0;
try { await rej(); } catch (e: any) { const a: any[] = []; for (let i = 0; i < 20000; i++) a.push({ i }); console.log(e.code, e.s, a.length); }
await 2;
console.log("end");
export {};
