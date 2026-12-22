// `class C extends URLSearchParams` constructs through %URLSearchParams%, so
// `super(init)` takes every init shape the direct constructor takes: a
// record, a pairs iterable, a Map and another URLSearchParams, not only a
// string (#17159).
class Implicit extends URLSearchParams {}
class Explicit extends URLSearchParams {
  constructor(init: any) {
    super(init);
  }
}

for (const C of [Implicit, Explicit] as any[]) {
  const label = C === Implicit ? "implicit" : "explicit";
  console.log(label, "record", new C({ a: "1", b: "2" }).toString(), new C({ a: "1" }).size);
  console.log(label, "pairs", new C([["a", "1"], ["b", "2"]]).toString());
  console.log(label, "map", new C(new Map([["m", "x y"]])).toString());
  console.log(label, "params", new C(new URLSearchParams("p=1&q=2")).toString());
  console.log(label, "string", new C("?s=1").toString());
  console.log(label, "none", new C().toString(), new C(undefined).size);
  try {
    new C([["only-one"]]);
    console.log(label, "bad tuple accepted");
  } catch (e: any) {
    console.log(label, "bad tuple", e.code);
  }
}
