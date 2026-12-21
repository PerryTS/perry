// String operations that copy a receiver or argument holding a lone surrogate
// keep the surrogate (#16746).
const units = (s: string) =>
  Array.from({ length: s.length }, (_, i) => s.charCodeAt(i).toString(16)).join(" ");

const lone = "\uD800a";
console.log("padStart", units(lone.padStart(4, "-")));
console.log("padEnd", units(lone.padEnd(4, "\uDC00")));
console.log("split", JSON.stringify("\uD800a\uDC00a".split("a")));
console.log("split limit", JSON.stringify("x\uD800,y,z".split(",", 2)));
console.log("replace", units("\uD800a\uD800a".replace("a", "b")));
console.log("replace $&", units("\uD800a".replace("a", "[$&$`]")));
console.log("replaceAll", units("\uD800a\uD800a".replaceAll("a", "\uDFFF")));
console.log("replace fn", units("a\uD800a".replace("a", () => "\uDBFF")));
console.log("replaceAll fn", units("a\uD800a".replaceAll("a", (m, i) => m + i + "\uDC01")));
console.log("raw", units(String.raw`\uD800${"\uDC00x"}y`));
console.log("raw sub", units(String.raw({ raw: ["<", ">"] }, "\uD801")));
console.log("big", units(lone.big()));
console.log("anchor", units("x".anchor('"\uDC00"')));
console.log("toLocaleLowerCase", units("\uD800ABC".toLocaleLowerCase()));
console.log("toLocaleUpperCase", units("\uDC00abc".toLocaleUpperCase("tr")));
console.log("join", units(new Uint8Array([1, 2, 3]).join("\uD800")));
