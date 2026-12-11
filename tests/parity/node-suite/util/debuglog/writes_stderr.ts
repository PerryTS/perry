// `debuglog` writes through `process.stderr.write`, so its lines land on
// stderr. The child's two streams are read apart.
import { spawnSync } from "node:child_process";
import { debuglog } from "node:util";

if (process.env.DEBUGLOG_CHILD) {
  debuglog("perryprobe")("value %d", 7);
  console.log("child done");
} else {
  const child = spawnSync(process.execPath, [...process.execArgv, process.argv[1]], {
    encoding: "utf8",
    env: { ...process.env, DEBUGLOG_CHILD: "1", NODE_DEBUG: "perryprobe" },
  });
  const line = /^PERRYPROBE \d+: value 7$/m;
  console.log("stdout:", JSON.stringify(child.stdout));
  console.log("on stderr:", line.test(child.stderr), "on stdout:", line.test(child.stdout));
}
