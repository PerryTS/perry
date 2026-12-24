// Protocol methods copied through symbol values read source and flags from their new receiver.
const ascii: any = /a/;
const splitter: any = { source: "\\p{L}", flags: "u" };
for (const key of [Symbol.match, Symbol.split]) splitter[key] = ascii[key];
console.log(JSON.stringify("aéb1".split(splitter)));
const keys = [Symbol.matchAll];
const matcher: any = { source: "\\P{L}", flags: "gu", [Symbol.match]: true, lastIndex: 0 };
matcher[keys[0]] = ascii[keys[0]];
console.log([..."aé1".matchAll(matcher)].map((m: any) => m[0]).join(","));
