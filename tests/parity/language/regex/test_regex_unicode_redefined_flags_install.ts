// Redefined flags turn split's species copy of an ASCII literal into a Unicode pattern.
const kelvin = /k/i;
Object.defineProperty(kelvin, "flags", { get() { return "iu"; } });
console.log("aKbKc".split(kelvin).length);
const word = /(?:)/;
Object.defineProperty(word, "source", { value: "\\p{Lu}" });
Object.defineProperty(word, "flags", { value: "u" });
console.log("aBcDe".split(word).join("|"));
