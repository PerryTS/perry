// Regression test: `new` on a value that IS the global `RegExp` constructor, reached through a
// local rebinding rather than the literal `RegExp` identifier, must produce a real,
// correctly-branded regex instance.
const RegExpCtor = RegExp;
const rSlash = new RegExpCtor("[/]");
const rRel = new RegExpCtor(`^\\.${rSlash.source}`);
console.log("rSlash-source:", rSlash.source);
console.log("rRel-test:", rRel.test("./foo"));
