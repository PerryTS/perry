// Regression test: `new` on a value that IS the global `RegExp` constructor, reached through a
// local rebinding rather than the literal `RegExp` identifier, must produce a real,
// correctly-branded regex instance.
const RegExpCtor = RegExp;
const re = new RegExpCtor("^\\.[a-z]+$", "i");
console.log("source:", re.source);
console.log("flags:", re.flags);
console.log("test-match:", re.test(".JS"));
console.log("test-nomatch:", re.test("nope"));
console.log("instanceof:", re instanceof RegExp);
