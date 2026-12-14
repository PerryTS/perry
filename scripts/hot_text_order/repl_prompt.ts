// A prompt/REPL on readline: a prompt with history and a completer, a small
// command table, a settings file looked up under the home directory, line
// events, Ctrl-C and close handling. It leaves when the input ends.
import * as readline from "node:readline";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

const commands = ["help", "add", "sum", "list", "set", "get", "clear", "quit"];
const vars = new Map<string, string>();
const numbers: number[] = [];
let handled = 0;

function loadSettings(): void {
  const file = path.join(os.homedir(), ".config", "repl-demo", "settings.json");
  try {
    if (!fs.existsSync(file)) return;
    const parsed = JSON.parse(fs.readFileSync(file, "utf8"));
    for (const k of Object.keys(parsed)) vars.set(k, String(parsed[k]));
  } catch {
    // no settings, defaults apply
  }
}

function complete(line: string): [string[], string] {
  const hits = commands.filter((c) => c.startsWith(line));
  return [hits.length ? hits : commands, line];
}

const rl = readline.createInterface({
  input: process.stdin,
  output: process.stdout,
  prompt: "repl> ",
  completer: complete,
  historySize: 50,
  terminal: process.stdin.isTTY === true,
});

function run(line: string): boolean {
  const [cmd, ...args] = line.trim().split(/\s+/);
  switch (cmd) {
    case "": return true;
    case "help": console.log("commands: " + commands.join(" ")); return true;
    case "add": for (const a of args) { const n = Number(a); if (!Number.isNaN(n)) numbers.push(n); } return true;
    case "sum": console.log(numbers.reduce((s, n) => s + n, 0)); return true;
    case "list": console.log(numbers.join(", ") || "(empty)"); return true;
    case "set": vars.set(args[0] ?? "", args.slice(1).join(" ")); return true;
    case "get": console.log(vars.get(args[0] ?? "") ?? "(unset)"); return true;
    case "clear": numbers.length = 0; vars.clear(); return true;
    case "quit": return false;
    default: console.error(`unknown command: ${cmd}`); return true;
  }
}

loadSettings();
rl.on("line", (line: string) => {
  handled++;
  if (!run(line)) return rl.close();
  rl.prompt();
});
rl.on("SIGINT", () => { console.log("^C"); rl.close(); });
rl.on("close", () => {
  console.log(`handled ${handled} lines, ${numbers.length} numbers, ${vars.size} variables`);
  clearTimeout(guard);
});
const guard = setTimeout(() => rl.close(), 4000);
rl.prompt();
