// K-B1: readline over process.stdin (stdin at EOF).
import readline from "readline";
const rl = readline.createInterface({ input: process.stdin });
const lines: string[] = [];
rl.on("line", (l) => lines.push(l));
rl.on("close", () => console.log("closed", lines.length));
