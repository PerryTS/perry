// the write is reached only through a value the narrowed read gives
class C { q = "c"; link(): any { return this; } }
const x: any = new C();
const o3: any = { go: (a: any) => { Object.setPrototypeOf(a, Object.prototype); } };
const o: any = { q: 7, link: () => o3 };
function pick(v: any): any { if (Object.getPrototypeOf(v) === Object.prototype) return v; return o; }
console.log(typeof pick(x).q);
const steps: any[] = [pick(process.argv.length > 9 ? x : o).link()];
for (const s of steps) if (s.go) s.go(x);
console.log(typeof pick(x).q, pick(x).q);
