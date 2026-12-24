// Regression tests for #6652 (pi wall #6): bare identifiers that resolve to
// Object.prototype-INHERITED members of the global object.
(globalThis as any).issue6652RuntimeGlobal = { prop: 42, greet: () => "hi" };
// @ts-ignore -- deliberately unresolvable at compile time
console.log("member:", issue6652RuntimeGlobal.prop, issue6652RuntimeGlobal.greet());
