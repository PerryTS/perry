// RegExp.prototype[Symbol.split] reads source and flags from any receiver.
const split = /a/[Symbol.split];
const receiver = { [Symbol.match]: true, source: "\\p{Script=Greek}", flags: "u", [Symbol.split]: split };
console.log("aαbβc".split(receiver as any).join("|"));
