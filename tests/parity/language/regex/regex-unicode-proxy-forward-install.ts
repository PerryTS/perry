// A Proxy over a fresh target answers with a RegExp's members from its get trap.
const ascii: any = /a/;
const indexed = new Proxy({}, {
  get(_target: any, key: any) {
    return key === "source" ? "\\p{L}" : key === "flags" ? "u" : ascii[key];
  },
});
console.log(JSON.stringify("aéb1".split(indexed as any)));
const reflected = new Proxy({}, {
  get(_target: any, key: any) {
    return key === "source" ? "\\p{Nd}" : key === "flags" ? "u" : Reflect.get(ascii, key);
  },
});
console.log(JSON.stringify("a1b2".split(reflected as any)));
