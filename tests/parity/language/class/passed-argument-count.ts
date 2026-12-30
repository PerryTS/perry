// The number of arguments reaches a parent that counts them, however many
// classes without a constructor lie between, and wherever they are declared.
const t = (label: string, f: () => any) => {
  try { console.log(label, String(f())); } catch (e: any) { console.log(label, "THROW", e.name, e.message); }
};
const nine = [1, 2, 3, 4, 5, 6, 7, 8, 9] as const;
const lengths = (K: any) => [
  new K().length, new K(3).length, new K(undefined).length, new K(3, undefined).length,
  new K(-1, undefined).length, new K(1, 2, 3, 4, 5, 6, 7, 8, 9).length, new K(...nine, undefined).length,
  Reflect.construct(K, [3, undefined]).length,
];
class MQ extends Array {}
class MR extends MQ {}
class MW extends MQ { constructor(...a: any[]) { super(...a); } }
class MP extends MR { constructor(a: any, b: any) { super(a, b); } }
t("module", () => lengths(MR));
t("module, written spread", () => lengths(MW));
t("module, written pair", () => [new MP(3, undefined).length, new MP(undefined, undefined).length]);
{
  class Q extends Array {}
  class R extends Q {}
  class S extends R { own = this.length; }
  class W extends R { constructor(...a: any[]) { super(...a); } }
  class P extends R { constructor(a: any, b: any) { super(a, b); } }
  class X extends W {}
  t("block, one", () => lengths(Q));
  t("block, two", () => lengths(R));
  t("block, three", () => lengths(S));
  t("block, field", () => (new S(3, undefined) as any).own);
  t("block, written spread", () => lengths(W));
  t("block, below written", () => lengths(X));
  t("block, written pair", () => [new P(3, undefined).length, new P(undefined, undefined).length]);
  t("block, direct", () => [new R(3, undefined).length, new R(-1, undefined).length, new R(1, 2, 3, 4, 5, 6, 7, 8, 9).length]);
}
const make = (tag: string) => {
  class Q extends Array { tag = tag; }
  class R extends Q { own = this.length; }
  return R;
};
t("function", () => [...lengths(make("a")), (new (make("b"))(1, undefined) as any).tag]);
const mix = (B: any) => class extends B {};
t("mixins", () => lengths(mix(mix(Array))));
class OverMixin extends mix(mix(Array)) {}
t("module over mixins", () => lengths(OverMixin));
{
  function Count(this: any) { this.length = arguments.length; }
  class Q extends (Count as any) {}
  class R extends Q {}
  t("a function", () => lengths(R));
  class Args { length: number; constructor() { this.length = arguments.length; } }
  class A extends Args {}
  class B extends A {}
  t("arguments", () => lengths(B));
  class Rest { length: number; constructor(...a: any[]) { this.length = a.length; } }
  class C extends Rest {}
  class D extends C {}
  t("rest", () => lengths(D));
  class Dflt { length: any; constructor(...a: any[]) { this.length = [a.length, a[9] === undefined, a[8]].join("/"); } }
  class E extends Dflt {}
  class F extends E { own = this.length; }
  t("fields after", () => (new F(...nine) as any).own);
}
