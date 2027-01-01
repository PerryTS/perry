// dev and ino tell whether two names are one file.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perry-file-identity-"));
const at = (name: string) => path.join(dir, name);
fs.writeFileSync(at("a"), "a");
fs.writeFileSync(at("b"), "b");
fs.linkSync(at("a"), at("link"));

const a = fs.statSync(at("a"));
const same = (name: string, other: fs.Stats) =>
  console.log(name, other.ino === a.ino, other.dev === a.dev, other.nlink);
console.log("set", a.ino > 0, a.dev > 0);
same("link", fs.statSync(at("link")));
same("lstat", fs.lstatSync(at("a")));
same("other file", fs.statSync(at("b")));
const fd = fs.openSync(at("a"), "r");
same("fstat", fs.fstatSync(fd));
fs.closeSync(fd);
same("promises", await fs.promises.stat(at("a")));
await new Promise<void>((done) => fs.stat(at("a"), (_, stats) => { same("callback", stats); done(); }));
const big = fs.statSync(at("a"), { bigint: true });
console.log("bigint", Number(big.ino) === a.ino, Number(big.dev) === a.dev);
fs.rmSync(dir, { recursive: true });
