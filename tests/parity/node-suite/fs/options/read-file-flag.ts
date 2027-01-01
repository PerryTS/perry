// readFile opens with the flag it is given, so a flag that only writes cannot read.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "readfile-flag-")));
const plain = (text: unknown) => String(text).replaceAll(root, "ROOT").replaceAll("\\", "/");
const failure = (e: any) =>
  `${e.code} ${e.errno} ${e.syscall} ${"path" in e ? plain(e.path) : "-"} | ${plain(e.message)}`;
const file = path.join(root, "file");
for (const flag of ["r", "r+", "a", "a+", "w", "w+", "ax", "wx"]) {
  const read = { flag, encoding: "utf8" } as const;
  fs.writeFileSync(file, "abc");
  try {
    console.log(flag, "sync", JSON.stringify(fs.readFileSync(file, read)));
  } catch (e) {
    console.log(flag, "sync", failure(e));
  }
  console.log(flag, "leaves", JSON.stringify(fs.readFileSync(file, "utf8")));
  fs.writeFileSync(file, "abc");
  await new Promise<void>((resolve) =>
    fs.readFile(file, read, (e, text) => {
      console.log(flag, "callback", e ? failure(e) : JSON.stringify(text));
      resolve();
    }),
  );
  fs.writeFileSync(file, "abc");
  await fs.promises.readFile(file, read).then(
    (text) => console.log(flag, "promise", JSON.stringify(text)),
    (e) => console.log(flag, "promise", failure(e)),
  );
}
const made = path.join(root, "made");
try {
  fs.readFileSync(made, { flag: "a" });
} catch (e) {
  console.log("missing", failure(e), fs.existsSync(made));
}
// A string that names no open is refused before the file is touched.
for (const flag of ["zz", "sr", "rs+"]) {
  fs.writeFileSync(file, "abc");
  const read = { flag, encoding: "utf8" } as const;
  try {
    console.log(JSON.stringify(flag), "sync", fs.readFileSync(file, read));
  } catch (e: any) {
    console.log(JSON.stringify(flag), "sync", e.code, e.message);
  }
  await fs.promises.readFile(file, read).then(
    (text) => console.log(JSON.stringify(flag), "promise", text),
    (e) => console.log(JSON.stringify(flag), "promise", e.code, e.message),
  );
}

fs.rmSync(root, { recursive: true });
