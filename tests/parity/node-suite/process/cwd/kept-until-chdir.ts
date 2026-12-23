// Node keeps the answer of `process.cwd()` until `process.chdir()`: a folder
// that is renamed or removed meanwhile keeps the name it was entered by, for
// `path.resolve` too. Files and child processes use the real folder. A Worker
// sees a `chdir` of the main thread.
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, realpathSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { isMainThread, parentPort, Worker } from "node:worker_threads";

if (isMainThread) main();
else parentPort!.on("message", (message) => {
  if (message === "end") parentPort!.close();
  else parentPort!.postMessage([process.cwd(), path.resolve("x")]);
});

async function main() {
  const start = process.cwd();
  const root = realpathSync(mkdtempSync(path.join(tmpdir(), "cwd-")));
  const show = (dir: string) => dir.replace(root, "ROOT");
  const child = () => {
    try { return show(execFileSync("/bin/pwd", ["-P"], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim()); }
    catch { return "no folder"; }
  };
  const report = (label: string) => console.log(label, show(process.cwd()), show(path.resolve("x")), show(path.relative(root, "y")));

  mkdirSync(path.join(root, "a/b"), { recursive: true });
  process.chdir(path.join(root, "a"));
  report("entered");
  writeFileSync("here", "");
  process.chdir("b");
  report("relative");
  process.chdir("..");
  report("up");

  renameSync(path.join(root, "a"), path.join(root, "renamed"));
  report("renamed");
  console.log("files use the real folder", existsSync("here"), existsSync(path.resolve("here")), child());

  for (const wrong of [path.join(root, "missing"), path.join(root, "renamed/here")]) {
    try { process.chdir(wrong); } catch (error: any) { console.log(error.code, show(error.path), show(error.dest)); }
    report("after a failed chdir");
  }
  process.chdir(".");
  report("chdir to the same folder");

  const worker = new Worker(fileURLToPath(import.meta.url));
  const ask = () => new Promise<string>((resolve) => {
    worker.once("message", (answer: string[]) => resolve(answer.map(show).join(" ")));
    worker.postMessage("ask");
  });
  console.log("worker", await ask());
  mkdirSync(path.join(root, "second"));
  process.chdir(path.join(root, "second"));
  console.log("worker after chdir", await ask());
  report("main after chdir");
  renameSync(path.join(root, "second"), path.join(root, "third"));
  console.log("worker after rename", await ask());
  worker.postMessage("end");
  await new Promise((resolve) => worker.once("exit", resolve));

  rmSync(path.join(root, "third"), { recursive: true });
  report("removed");
  console.log("files", existsSync("."), existsSync(".."));
  process.chdir(start);
  console.log("back", process.cwd() === start, path.resolve("x") === path.join(start, "x"));
  rmSync(root, { recursive: true });
}
