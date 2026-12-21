// A short (inline) string in the OPTIONS or ARGS slot of every child_process
// entry. Codegen handed the runtime a stripped pointer for these operands: an
// inline string became a non-GC scratch header that `execSync` boxed as an
// object pointer and rooted across its option reads. Node: `execSync`/`exec`
// spread a string option into an object of index keys (no option is set);
// spawn/spawnSync/execFile/execFileSync/fork throw ERR_INVALID_ARG_TYPE.
import { execSync, exec, spawnSync, spawn, execFileSync, execFile, fork } from "node:child_process";

const S = (s: string): string => s.charAt(0) + s.slice(1);

function t(name: string, f: () => unknown): void {
  try {
    const r: any = f();
    let shown: string;
    if (r === undefined) shown = "undefined";
    else if (Buffer.isBuffer(r)) shown = "Buffer " + JSON.stringify(r.toString());
    else if (typeof r === "string") shown = "string " + JSON.stringify(r);
    else shown = typeof r;
    console.log(name, "ok", shown);
  } catch (e: any) {
    console.log(name, "throw", e.code, e.message.split("\n")[0]);
  }
}

// execSync: options as a short string (literal and runtime-built), and long.
t("execSync opts lit", () => execSync("echo a", "utf8" as any));
t("execSync opts rt", () => execSync(S("echo b"), S("utf8") as any));
t("execSync opts long", () => execSync("echo c", S("not-an-option-bag") as any));
// spawnSync / spawn: args and options as short strings.
t("spawnSync args", () => spawnSync("echo", S("ab") as any));
t("spawnSync opts", () => spawnSync("echo", ["a"], S("utf8") as any));
t("spawn args", () => spawn("echo", S("ab") as any));
t("spawn opts", () => spawn("echo", ["a"], S("utf8") as any));
// execFileSync / execFile: args and options as short strings.
t("execFileSync args", () => execFileSync("echo", S("ab") as any));
t("execFileSync opts", () => execFileSync("echo", ["a"], S("utf8") as any));
t("execFile args", () => execFile("echo", S("ab") as any, () => {}));
t("execFile opts", () => execFile("echo", ["a"], S("utf8") as any, () => {}));
// fork: both throw before anything is spawned.
t("fork args", () => fork("./none.js", S("ab") as any));
t("fork opts", () => fork("./none.js", [], S("ab") as any));
// exec: a short string option, the callback in the third slot.
exec(S("echo d"), S("utf8") as any, (err: any, stdout: any) => {
  console.log("exec opts", err === null, typeof stdout, JSON.stringify(String(stdout)));
});
