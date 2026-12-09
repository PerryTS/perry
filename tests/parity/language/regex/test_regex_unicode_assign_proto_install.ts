// Object.assign copies an own `__proto__` data property through [[Set]], which installs a RegExp prototype.
const assigned: any = { source: "\\p{L}", flags: "u" };
Object.assign(assigned, { ["__proto__"]: /a/ });
console.log(JSON.stringify("aéb1".split(assigned)));
const parsed: any = { source: "\\p{Nd}", flags: "u" };
Object.assign(parsed, JSON.parse('{"__proto__": 1}'), { ["__proto__"]: /a/ });
console.log(JSON.stringify("a1b2".split(parsed)));
