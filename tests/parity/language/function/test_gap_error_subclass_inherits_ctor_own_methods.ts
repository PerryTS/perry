// A method stored on Error is inherited by the constructors below it: the
// native error constructors and program classes that extend them. An own
// `apply` or `call` there answers instead of Function.prototype's.
class X extends TypeError {}
const E: any = Error;
E.apply = function (...a: any[]) { return "own apply " + a.length; };
E.extra = () => "extra";
const t = (n: string, g: () => any) => {
  try { console.log(n, g()); } catch (e: any) { console.log(n, e.constructor.name, e.message); }
};
const XX: any = X;
t("subclass apply", () => XX.apply(null, []));
t("subclass apply, direct name", () => (X as any).apply(null, []));
t("subclass apply is a function", () => typeof XX.apply);
t("subclass extra", () => XX.extra());
t("subclass call", () => typeof XX.call);
t("native subclass apply", () => (TypeError as any).apply(null, []));
class A { static call(x: any) { return "A.call " + x; } }
class B extends A {}
t("program static call", () => (B as any).call(1));
