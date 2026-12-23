// `padStart()` / `padEnd()` with no arguments: maxLength is undefined, ToLength 0,
// so the result is the string itself (was a codegen compile error).
const s = "ab";
console.log(JSON.stringify(s.padEnd()), JSON.stringify(s.padStart()));
const t: any = "xyz";
console.log(t.padEnd().length, "q".padEnd(), String(1).padStart());
