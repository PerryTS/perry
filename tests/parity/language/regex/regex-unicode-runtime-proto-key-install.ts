// parity-compile-argv: --allow-computed-proto-writes
// DECISIONS 217: this case writes "__proto__" through a computed or copied key,
// which stops a default build (exit 70); the flag gives the Node treatment tested here.
// A write through a run-time key equal to `__proto__` installs a RegExp prototype.
const key = ["__pro", "to__"].join("");
const joined: any = { source: "\\p{L}", flags: "u" };
joined[key] = /a/;
console.log(JSON.stringify("aéb1".split(joined)));
const source: any = JSON.parse('{"source": "\\\\p{Nd}", "flags": "u", "__proto__": 0}');
const copied: any = {};
for (const name in source) copied[name] = name === "__proto__" ? /a/ : source[name];
console.log(JSON.stringify("a1b2".split(copied)));
