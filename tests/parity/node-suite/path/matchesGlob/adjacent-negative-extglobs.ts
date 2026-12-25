// #16286: a run of adjacent negative extglobs no longer overflows the native
// stack. Short runs match as in Node. A run of 16000 groups, within the
// 65536-unit length limit, throws the catchable SyntaxError that a too-large
// pattern maps to instead of aborting the process.
// Node is no oracle for that run: it builds an ever-growing regular
// expression and runs out of heap, so only Perry runs it and Node prints the
// expected line.
import path from "node:path";
for (const n of [1, 3, 8]) {
  const pattern = "!(x)".repeat(n);
  console.log(n, path.matchesGlob("y", pattern), path.matchesGlob("x", pattern));
}
if ((process.versions as any).perry === undefined) {
  console.log("16000 threw SyntaxError");
} else {
  try {
    console.log(16000, path.matchesGlob("y", "!(x)".repeat(16000)));
  } catch (e: any) {
    console.log(16000, "threw", e.name);
  }
}
console.log("still running");
