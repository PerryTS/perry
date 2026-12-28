// The text of an uncaught error is built from its `name` and `message`: a
// getter of the class runs for it, a `toString` of the class or not.
import { spawnSync } from "node:child_process";
const seen = new Set<string>();
const note = (key: string) => { if (!seen.has(key)) { seen.add(key); console.log("get", key); } };
class Named extends Error { get name() { note("name"); return "Named"; } }
class Shown extends Error { get name() { note("name"); return "Shown"; } toString() { return "shown"; } }
const which = process.env.GETTER_CASE;
if (which === "named") throw new Named("a");
if (which === "shown") throw new Shown("b");
if (which === "rejected") Promise.reject(new Named("c"));
if (!which) {
  const own = process.argv[1] && process.argv[1].endsWith(".ts") ? [process.argv[1]] : [];
  for (const name of ["named", "shown", "rejected"]) {
    const child = spawnSync(process.execPath, own, { env: { ...process.env, GETTER_CASE: name }, encoding: "utf8" });
    console.log(name, child.status, child.stdout.trim());
  }
}
