// K-B1: child_process with inherited stdio shares the parent's fds.
import { spawnSync } from "child_process";
const r = spawnSync("sh", ["-c", "echo child says hi"], { stdio: "inherit" });
console.log("status", r.status);
