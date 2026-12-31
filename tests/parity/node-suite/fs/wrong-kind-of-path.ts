// What a call on a path of the wrong kind throws: a file for a link or a directory, a
// directory for a file.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "wrong-kind-")));
const plain = (text: unknown) => String(text).replaceAll(root, "ROOT").replaceAll("\\", "/");
const failure = (e: any) =>
  `${e.code} ${e.errno} ${e.syscall} ${"path" in e ? plain(e.path) : "-"} | ${plain(e.message)}`;
const file = path.join(root, "file");
const dir = path.join(root, "dir");
fs.writeFileSync(file, "abc");
fs.mkdirSync(dir);

function sync(name: string, run: () => unknown) {
  try {
    console.log(name, "->", plain(run()));
  } catch (e) {
    console.log(name, failure(e));
  }
}
const callback = (name: string, run: (done: (e: any) => void) => void) =>
  new Promise<void>((resolve) =>
    run((e) => {
      console.log(name, "callback", e ? failure(e) : "ok");
      resolve();
    }),
  );
const promised = (name: string, run: () => Promise<unknown>) =>
  run().then(
    () => console.log(name, "promise ok"),
    (e) => console.log(name, "promise", failure(e)),
  );

for (const at of [file, dir]) sync("readlink", () => fs.readlinkSync(at));
await callback("readlink", (done) => fs.readlink(file, done));
await promised("readlink", () => fs.promises.readlink(file));

sync("readdir", () => fs.readdirSync(file));
sync("readdir recursive", () => fs.readdirSync(file, { recursive: true }));
sync("readdir types", () => fs.readdirSync(file, { withFileTypes: true }));
await callback("readdir", (done) => fs.readdir(file, done));
await promised("readdir", () => fs.promises.readdir(file));
sync("opendir", () => fs.opendirSync(file));
await callback("opendir", (done) => fs.opendir(file, done));
await promised("opendir", () => fs.promises.opendir(file));

for (const flag of ["r", "w", "w+", "wx"]) {
  sync(`open ${flag}`, () => {
    fs.closeSync(fs.openSync(dir, flag));
    return "opened";
  });
}
await callback("open w", (done) => fs.open(dir, "w", done));
await promised("open w", () => fs.promises.open(dir, "w"));
sync("readFile", () => fs.readFileSync(dir));
await callback("readFile", (done) => fs.readFile(dir, done));
await promised("readFile", () => fs.promises.readFile(dir));
sync("writeFile", () => fs.writeFileSync(dir, "x"));
await callback("writeFile", (done) => fs.writeFile(dir, "x", done));
await promised("writeFile", () => fs.promises.writeFile(dir, "x"));
sync("mkdir below a file", () => fs.mkdirSync(path.join(file, "x"), { recursive: true }));

fs.rmSync(root, { recursive: true });
