// sizes: 200 1500
// operation: one command line parsed
import { Command } from "commander";
const N = Number(process.argv[2] ?? 1);
let sum = 0;
for (let r = 0; r < N; r++) {
  const program = new Command().name("tool").exitOverride()
    .option("-v, --verbose", "verbose output").option("-p, --port <number>", "port", "3000")
    .option("-t, --tag <tags...>", "tags").argument("<file>", "input file");
  program.parse(["-v", "--port", String(8000 + (r % 100)), "input.txt", "--tag", "a", "b"], { from: "user" });
  sum += Number(program.opts().port) + program.args.length;
}
console.log(sum);
