// Text output writes a lone surrogate as U+FFFD and keeps the rest of the string.
const high = "\uD800";
console.log(high + "a");
console.log("x\uDC00", "\uD83D\uDE00", "é" + high);
console.log("%s!", high);
console.error("\uDFFFz");
console.log("ab\uD801".slice(1), `t${high}`, high + "\uDC00");
console.log(new Error(high + "e").message);
