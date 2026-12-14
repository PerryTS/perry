// DECISIONS 217 (deliberate difference from Node): a for-in copy of an object
// with an own "__proto__" key (JSON.parse) stops the program (exit 70) at the
// copied write. Node changes the target's prototype.
const parsed = JSON.parse('{"__proto__": {"x": 1}, "y": 2}');
const out: any = {};
console.log("before");
for (const key in parsed) out[key] = parsed[key];
console.log("after", out.x);
