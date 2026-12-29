// A module that exports `then`: `import()` of it resolves with what `then`
// passes to the function it is handed.
export const then = (ok) => {
  const r = ok("direct then");
  console.log("resolve returned", r === undefined, typeof r, r ?? "nullish");
};
