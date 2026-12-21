// VR-3b S0 arm `vruntyped`: a record passed by a call
// that is no typed call of one body. Correct: R5UntypedCall rejects the
// template, which stays a heap object. Sabotaged (the rule ignored): `use`
// takes the record as its lanes, the untyped call hands a copy to `use`'s
// boxed entry, and check mode reports the record there with 86.
// The helpers call themselves so that the inliner leaves the calls in place.
// Their second parameter is a boolean: a Number the signature carries as an
// int32 makes `use(r, depth - 1)` a call outside the parameter's interval,
// no typed call, and then `use` has no Record slot and nothing uses the claim.
function use(r: { a: number; b: number }, again: boolean): number {
  if (again) return use(r, false);
  return r.a + r.b;
}
function other(r: { a: number; b: number }, again: boolean): number {
  if (again) return other(r, false);
  return r.a - r.b;
}
const u = { a: Math.random() > 2 ? 1 : 2, b: 3 };
const fs = [use, other];
console.log(fs[u.b - 3](u, true) + use(u, true));
