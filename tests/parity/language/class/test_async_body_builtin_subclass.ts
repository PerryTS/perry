class A extends Array<number> { twice() { return this.length * 2; } }
class Deeper extends A {}
class Tagged extends Array<number> { tag = "t"; }
class M extends Map<string, number> { constructor(...more: [string, number][]) { super([["p", 1], ...more]); } }
class S extends Set<number> {}
class D extends Date {}
class E extends TypeError {}
class P { y: number; constructor(y: number) { this.y = y; } }
class Q extends P {}
async function build(three: Promise<number>): Promise<string> {
  const a: any = new A(); a.push(1); a[2] = 5;
  const d = new Deeper(7, 8), t: any = new Tagged(4, await three);
  return [a.length, a.join("-"), a.twice(), new A(3).length, d.twice(), d.join(), t.tag, t.join(),
    new M(["q", 2]).size, new S([1, 1, 2]).has(2), new D(0).getTime(), new E("boom").message, new E().message === "",
    JSON.stringify(new A(1, 2)), new Q(6).y].join(" ");
}
async function instances(q: any): Promise<string> {
  const a: any = new A(), e: any = new E("x");
  return [a instanceof A, a instanceof Deeper, a instanceof Array, new Deeper() instanceof A, e instanceof E, e instanceof P,
    q instanceof P, q instanceof Q, null instanceof (A as any), a instanceof Map].join(" ");
}
async function main() {
  console.log(await build(Promise.resolve(3)));
  console.log(await instances(new Q(1)));
}
main();
