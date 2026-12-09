// A computed member call reaches RegExp.prototype.compile.
const key = ["com", "pile"].join("");
const recompiled: any = /a/;
recompiled[key]("\\p{Script=Greek}+", "u");
console.log(recompiled.test("αβ"), recompiled.test("ab"), recompiled.flags);
