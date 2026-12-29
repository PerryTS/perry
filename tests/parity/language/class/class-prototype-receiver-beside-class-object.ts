class C { x = 3; static x = 50; f(): number { return this.x + 1; } g(): number { return this.x; } }
function run(o: C): number { return o.g(); }
for (let i = 0; i < 10; i++) run(new C());
(C as any).g = C.prototype.g;
console.log(run(C as any), run(C.prototype));
