// Descriptors the parent opened work in the child under their own numbers, and
// closing one there closes the descriptor itself, so the peer reads EOF.
import { spawn } from "child_process";
import { closeSync, mkdtempSync, openSync, readFileSync, rmSync, writeFileSync } from "fs";
import { tmpdir } from "os";
import { join } from "path";

if (process.env.INHERITED_FD_CHILD) {
  console.log("fd3:", readFileSync(3, "utf8").trim());
  console.log("fd7:", readFileSync(7, "utf8").trim());
  closeSync(4);
  process.stdin.once("data", () => {
    console.log("child outlived its closed descriptor");
    process.exit(0);
  });
} else {
  const dir = mkdtempSync(join(tmpdir(), "perry-inherited-"));
  writeFileSync(join(dir, "three"), "three\n");
  writeFileSync(join(dir, "seven"), "seven\n");
  const three = openSync(join(dir, "three"), "r");
  const seven = openSync(join(dir, "seven"), "r");
  const child = spawn(process.execPath, [process.argv[1]], {
    env: { ...process.env, INHERITED_FD_CHILD: "1" },
    stdio: ["pipe", "inherit", "inherit", three, "pipe", "ignore", "ignore", seven],
  });
  const peer: any = child.stdio[4];
  peer.resume();
  peer.on("end", () => {
    console.log("peer saw EOF");
    child.stdin!.write("go\n");
  });
  child.on("close", (code) => {
    closeSync(three);
    closeSync(seven);
    rmSync(dir, { recursive: true, force: true });
    console.log("exit", code);
  });
}
