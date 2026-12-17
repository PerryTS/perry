// execFile / execFileSync with a short file name (at most 5 ASCII bytes). A
// short string literal is its inline (SSO) value, and the file operand was
// stripped with the object mask, so the runtime read the name's bytes as a
// string header address: `execFileSync("echo", ["hi"])` ended with SIGSEGV.
import { execFile, execFileSync } from "node:child_process";
const S = (s: string): string => s.charAt(0) + s.slice(1);

console.log("literal:", JSON.stringify(String(execFileSync("echo", ["hi"]))));
console.log("literal utf8:", JSON.stringify(execFileSync("echo", ["a", "abc", "abcde"], { encoding: "utf8" })));
console.log("computed:", JSON.stringify(String(execFileSync(S("echo"), [S("hi")]))));
console.log("no args:", JSON.stringify(String(execFileSync("true"))));
console.log("cwd:", JSON.stringify(execFileSync("pwd", [], { encoding: "utf8", cwd: "/" })));
try {
  execFileSync("nope", []);
} catch (e: any) {
  console.log("missing:", e.code, e.path, JSON.stringify(e.spawnargs));
}
execFile("echo", ["cb"], (err, out) => {
  console.log("execFile:", err === null, JSON.stringify(out));
  execFile(S("echo"), [S("x")], { encoding: "utf8" }, (e2, o2) => {
    console.log("execFile computed:", e2 === null, JSON.stringify(o2));
    execFile("nope", (e3: any) => console.log("execFile missing:", e3 && e3.code));
  });
});
