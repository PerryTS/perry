// A path result has the default encoding utf8: a string without a second argument, a Buffer for "buffer".
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

const dir: any = fs.mkdtempSync(path.join(os.tmpdir(), "path-result-"));
console.log(typeof dir, typeof dir === "string" ? "string" : "other", Buffer.isBuffer(dir));
fs.symlinkSync("target", path.join(dir, "link"));
const link: any = fs.readlinkSync(path.join(dir, "link"));
console.log(typeof link === "string" ? link + 1 : "other", link.length);
const real: any = fs.realpathSync(dir);
console.log(typeof real === "string" ? "string" : "other", path.basename(real) === path.basename(dir));
const raw: any = fs.readlinkSync(path.join(dir, "link"), "buffer");
console.log(typeof raw === "string" ? "string" : "other", Buffer.isBuffer(raw), raw.length);
fs.unlinkSync(path.join(dir, "link"));
fs.rmdirSync(dir);
