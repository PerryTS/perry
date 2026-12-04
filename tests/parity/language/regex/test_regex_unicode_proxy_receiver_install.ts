// A Proxy over an ASCII literal supplies split's species source and flags.
const ascii = /a/;
const receiver = new Proxy(ascii, {
  get(target: any, key: any) {
    if (key === "source") return "\\p{Script=Greek}";
    if (key === "flags") return "u";
    const value = target[key];
    return typeof value === "function" ? value.bind(target) : value;
  },
});
console.log("aαbβc".split(receiver as any).join("|"));
