class C { x = 3; who(): string { return this === (C.prototype as any) ? "proto" : this instanceof C ? "inst" : "other"; } }
function run(o: C): string { return o.who(); }
for (let i = 0; i < 10; i++) run(new C());
const p: any = C.prototype;
console.log(run(new C()), run(p), p.who(), C.prototype.who.call(p));
