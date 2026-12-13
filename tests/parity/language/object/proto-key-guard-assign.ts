// DECISIONS 217 (deliberate difference from Node): Object.assign copying an
// own "__proto__" key (JSON.parse) stops the program (exit 70). Node runs the
// __proto__ setter on the target.
const parsed = JSON.parse('{"__proto__": {"x": 1}, "y": 2}');
console.log("before");
const out: any = Object.assign({}, parsed);
console.log("after", out.x);
