// `import()` of a module that exports `then` runs a thenable job on the
// namespace; the resolve function it hands over returns undefined
// (ECMA-262 27.2.1.3.2 step 16).
const th = {
  then(ok, no) {
    const r = ok("v");
    console.log(r === undefined ? "undefined" : "not undefined", r ?? "nullish", typeof r);
    const q = no("e");
    console.log(typeof q, q || "falsy");
  },
};
// One step at a time: the order of jobs of separate chains is not the subject.
await Promise.resolve(th).then((v) => console.log("got2", v));
console.log("await", await th);
await import("./fixtures/namespace_tag/thenable.mjs").then((v) => console.log("got", v));
