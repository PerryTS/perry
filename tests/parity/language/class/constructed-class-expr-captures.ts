// `new (class { .. })()` holds the locals its members name, in a field, a
// method, an arrow and the constructor.
function field(s: string) {
  return new (class { m = s; })().m;
}
function method(s: string) {
  return new (class { m() { return s + 1; } })().m();
}
function arrow(s: string) {
  return new (class { m = () => s + 1; })().m();
}
function inConstructor(s: string) {
  return new (class { m: any; constructor(p: number) { this.m = () => s + p; } })(2).m();
}
function two(n: number, s: string) {
  const c = new (class { a = n; b = s; both() { return [n, s]; } })();
  return [c.a, c.b, ...c.both()].join();
}
function changed() {
  let v: any = 1;
  const c = new (class { read() { return v; } })();
  v = "later";
  return c.read();
}
class Base {
  given: number;
  constructor(...xs: any[]) { this.given = xs.length; }
  v() { return 1; }
}
const derived = (s: string) => {
  const c = new (class extends Base { f = s; m() { return s + this.given; } a = () => s + super.v(); })(7, 8);
  return [c.f, c.m(), c.a()].join();
};
for (let i = 0; i < 2; i++) {
  console.log(field("a" + i), method("b"), arrow("c"), inConstructor("d"), two(i, "e"), changed(), derived("g"));
}
export {};
