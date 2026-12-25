// A descriptor in stdio[3] or later reaches the child under its slot's number,
// whichever numbers the parent's descriptors have.
import { execFileSync, execSync, spawn, spawnSync } from "node:child_process";
import { closeSync, fstatSync, mkdtempSync, openSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const dir = mkdtempSync(join(tmpdir(), "perry-extra-fds-"));
const open = (name: string, flags = "r") => {
  const file = join(dir, name);
  if (flags === "r") writeFileSync(file, `${name}\n`);
  return openSync(file, flags);
};
const [three, four, six] = [open("three"), open("four"), open("six")];
const log = open("log", "w");
const stdio: any = ["ignore", "pipe", "pipe", three, four, "ignore", six, log];
const script = "cat <&3; cat <&4; cat <&5; cat <&6; echo logged >&7";
const rewound = () => [three, four, six].forEach((fd) => closeSync(fd));

const sync = spawnSync("/bin/sh", ["-c", script], { stdio, encoding: "utf8" });
console.log("spawnSync", sync.status, JSON.stringify(sync.stdout), JSON.stringify(sync.stderr));
console.log("log", JSON.stringify(readFileSync(join(dir, "log"), "utf8")));

const again = open("again");
const extra: any = ["ignore", "pipe", "pipe", again];
console.log("execFileSync", execFileSync("/bin/cat", ["/dev/fd/3"], { stdio: extra }).toString().trim());
const last = open("last");
console.log("execSync", execSync("cat <&3", { stdio: ["ignore", "pipe", "pipe", last] }).toString().trim());

const bad = spawnSync("/bin/sh", ["-c", "true"], { stdio: ["ignore", "pipe", "pipe", 987] });
console.log("closed descriptor", bad.status, (bad.error as any)?.code);
const isOpen = (fd: number) => {
  try {
    return Boolean(fstatSync(fd));
  } catch {
    return false;
  }
};
let free = 3;
while (isOpen(free)) free++;
const own: any[] = Array.from({ length: free + 1 }, (_, fd) => (fd < 3 ? "pipe" : "ignore"));
own[free] = free;
const same = spawnSync("/bin/sh", ["-c", "true"], { stdio: own });
console.log("closed descriptor in its own slot", same.status, (same.error as any)?.code);

const live = open("live");
const child = spawn("/bin/sh", ["-c", "cat <&4"], { stdio: ["ignore", "inherit", "inherit", "ignore", live] });
child.on("close", (code) => {
  rewound();
  [log, again, last, live].forEach((fd) => closeSync(fd));
  rmSync(dir, { recursive: true, force: true });
  console.log("spawn", code);
});
