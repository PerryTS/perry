// The legacy `__proto__` setter installs a RegExp prototype without naming `__proto__` as a member.
const setPrototype = ({} as any).__lookupSetter__("__proto__");
const receiver: any = { source: "\\p{L}", flags: "u" };
setPrototype.call(receiver, /a/);
console.log(JSON.stringify("aéb1".split(receiver)));
