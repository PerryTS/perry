// realpath walks the path: its error names the first part that is missing. The native
// form asks the system and names the whole path.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "realpath-missing-")));
const plain = (text: unknown) => String(text).replaceAll(root, "ROOT").replaceAll("\\", "/");
const failure = (e: any) =>
  `${e.code} ${e.errno} ${e.syscall} ${"path" in e ? plain(e.path) : "-"} | ${plain(e.message)}`;
fs.mkdirSync(path.join(root, "dir"));
// A junction needs no privilege on Windows; other systems ignore the type.
fs.symlinkSync(path.join(root, "dir"), path.join(root, "link"), "junction");
fs.symlinkSync(path.join(root, "gone"), path.join(root, "broken"), "junction");

const parts = ["no", "no/x/y", "dir/no/x", "link/no/x", "broken", "broken/x", "dir/../no/x"];
for (const part of parts) {
  const at = root + "/" + part;
  for (const [name, run] of [
    ["realpathSync", () => fs.realpathSync(at)],
    ["native", () => fs.realpathSync.native(at)],
  ] as const) {
    try {
      console.log(part, name, plain(run()));
    } catch (e) {
      console.log(part, name, failure(e));
    }
  }
  await new Promise<void>((resolve) =>
    fs.realpath(at, (e) => {
      console.log(part, "realpath", failure(e));
      resolve();
    }),
  );
}
console.log(plain(fs.realpathSync(path.join(root, "link"))));

fs.rmSync(root, { recursive: true });
