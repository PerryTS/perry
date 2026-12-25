// An object inheriting from an ASCII literal supplies its own source and flags.
const ascii = /a/;
const literal = { __proto__: ascii, source: "\\p{Script=Greek}", flags: "u" };
console.log("aαbβc".split(literal as any).join("|"));
const assigned: any = { source: "\\p{Nd}", flags: "u" };
assigned.__proto__ = ascii;
console.log("a1b2c".split(assigned).join("|"));
const created = Object.create(ascii, { source: { value: "\\p{Lu}" }, flags: { value: "u" } });
console.log("aBcDe".split(created).join("|"));
