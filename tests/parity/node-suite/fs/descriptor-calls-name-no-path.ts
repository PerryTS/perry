// A call on a descriptor that a path function opened fails without that path.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perry-fd-errors-"));
const file = path.join(dir, "file");
fs.writeFileSync(file, "hello");
const show = (name: string, error: any) =>
  console.log(name, error?.code, error?.syscall, "path" in Object(error), error?.message.replaceAll(dir, "DIR"));
const sync = (name: string, act: () => unknown) => {
  try { console.log(name, act()); } catch (error) { show(name, error); }
};

sync("truncateSync", () => fs.truncateSync(dir));
sync("appendFileSync", () => fs.appendFileSync(dir, "x"));
sync("writeFileSync", () => fs.writeFileSync(dir, "x"));
sync("truncateSync of nothing", () => fs.truncateSync(path.join(dir, "none")));
await new Promise<void>((done) => fs.truncate(dir, (error) => { show("truncate", error); done(); }));
await new Promise<void>((done) => fs.appendFile(dir, "x", (error) => { show("appendFile", error); done(); }));
await fs.promises.truncate(dir).catch((error) => show("promises.truncate", error));
await fs.promises.appendFile(dir, "x").catch((error) => show("promises.appendFile", error));

const fd = fs.openSync(file, "r");
sync("readvSync of no buffers", () => fs.readvSync(fd, []));
await new Promise<void>((done) => fs.readv(fd, [], (error, read) => {
  if (error) show("readv of no buffers", error);
  else console.log("readv of no buffers", read);
  done();
}));
fs.closeSync(fd);
fs.rmSync(dir, { recursive: true });
