class C { x = 3; name = "n"; f(): string { const v: any = this.x; return (v || "falsy") + "|" + typeof v + "|" + (v === undefined) + "|" + (this.name ?? "nullish"); } }
function run(o: C): string { return o.f(); }
for (let i = 0; i < 10; i++) run(new C());
console.log(run(new C()));
console.log(run(C.prototype));
