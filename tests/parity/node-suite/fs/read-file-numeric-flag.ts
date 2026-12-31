// readFile opens with the flags it is given as a number.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const { O_CREAT, O_RDONLY, O_RDWR, O_WRONLY } = fs.constants;
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perry-read-flag-"));
const file = path.join(dir, "file");
fs.writeFileSync(file, "hello");
const say = (name: string, error: any, text?: string) =>
  console.log(name, error ? `${error.code} ${error.syscall}` : JSON.stringify(text));

for (const [name, target, flag] of [
  ["read", file, O_RDONLY], ["write only", file, O_WRONLY], ["create", path.join(dir, "new"), O_RDWR | O_CREAT],
] as [string, string, any][]) {
  const options = { flag, encoding: "utf8" as const };
  try { say(`${name} sync`, null, fs.readFileSync(target, options)); } catch (error) { say(`${name} sync`, error); }
  if (name === "create") { console.log("made", fs.existsSync(target)); fs.unlinkSync(target); }
  await new Promise<void>((done) => fs.readFile(target, options, (error, text) => { say(`${name} callback`, error, text); done(); }));
  if (name === "create") { console.log("made", fs.existsSync(target)); fs.unlinkSync(target); }
  await fs.promises.readFile(target, options).then((text) => say(`${name} promise`, null, text), (error) => say(`${name} promise`, error));
}
fs.rmSync(dir, { recursive: true });
