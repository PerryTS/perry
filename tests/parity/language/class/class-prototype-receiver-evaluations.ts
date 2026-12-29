function make(tag: string): any {
  return class Inner { v = tag; [tag + "K"](): string { return "k" + tag; } who(n: number): string { return tag + String(this.v) + n; } get t(): string { return tag; } };
}
const X = make("x"), Y = make("y"), Z = make("z");
for (const C of [X, Y, Z]) {
  const p: any = C.prototype, o: any = new C();
  console.log(Reflect.ownKeys(p).map(String).sort().join(","), p.who.length, p.who(1), o.who(2), p.t, o instanceof C, p.isPrototypeOf(o), p.v);
}
console.log(X.prototype.who === Y.prototype.who, X.prototype.isPrototypeOf(new Y()));
class S extends Y { who(n: number): string { return "S" + super.who(n); } }
console.log(new S().who(3), (S.prototype as any).who(4), S.prototype);
