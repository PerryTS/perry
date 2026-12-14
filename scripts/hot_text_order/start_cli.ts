// Process start to exit of a command-line tool: argument parsing, the
// environment, a config file probe, module start, one line of output.
// Run as `start_cli.ts --version` and `start_cli.ts status`.
import { parseArgs } from "node:util";
import * as fs from "node:fs";
import * as path from "node:path";
import * as os from "node:os";
import { VERSION, Registry, formatTable, defaults } from "./start_cli_lib.ts";

const registry = new Registry()
  .add({ name: "status", summary: "show the state", run: () => { console.log(formatTable([["home", os.homedir() ? "set" : "unset"], ["cwd", path.basename(process.cwd()) ? "ok" : "?"]])); return 0; } })
  .add({ name: "help", summary: "list commands", run: () => { console.log(registry.names().join(" ")); return 0; } });

function loadConfig(): Record<string, unknown> {
  const file = path.join(process.env.HOME ?? os.homedir(), ".config", "perry-hot-text-corpus.json");
  if (!fs.existsSync(file)) return { ...defaults };
  try { return { ...defaults, ...JSON.parse(fs.readFileSync(file, "utf8")) }; } catch { return { ...defaults }; }
}

const { values, positionals } = parseArgs({
  args: process.argv.slice(2),
  options: { version: { type: "boolean", short: "v" }, verbose: { type: "boolean" }, model: { type: "string" } },
  allowPositionals: true,
  strict: false,
});
const config = loadConfig();
if (values.version) {
  console.log(`corpus-cli ${VERSION}`);
  process.exit(0);
}
const command = registry.get(positionals[0] ?? "help");
const code = command ? command.run(positionals.slice(1)) : 2;
if (values.verbose) console.error(JSON.stringify(config));
process.exitCode = code;
