// fs.realpath.native and fs.realpathSync.native.
import * as fs from "node:fs";
import def from "node:fs";
import { realpath, realpathSync } from "node:fs";
for (const f of [fs.realpath, fs.realpathSync] as any[]) {
  const d = Object.getOwnPropertyDescriptor(f, "native")!;
  console.log(typeof d.value, d.writable, d.enumerable, d.configurable, JSON.stringify(d.value.name), d.value.length, Object.keys(f));
}
console.log(realpath.native === def.realpath.native, realpathSync.native === fs.realpathSync.native);
const here = fs.realpathSync(".");
console.log(fs.realpathSync.native(".") === here, realpathSync.native(".", "utf8") === here, def.realpathSync.native(".") === here);
const { native } = realpathSync;
console.log(native ? native(".") === here : "none", Buffer.isBuffer(native(".", "buffer")));
for (const args of [["./no such file"], [1], []] as any[]) {
  try {
    console.log((realpathSync as any).native(...args));
  } catch (e: any) {
    console.log(e.name, e.code, e.syscall, e.path);
  }
}
try {
  (realpath as any).native(".");
} catch (e: any) {
  console.log(e.name, e.code);
}
realpath.native("./no such file", (error: any, found) => {
  console.log(error.code, error.syscall, found);
  fs.realpath.native(".", (error, found) => {
    console.log(error, found === here);
    realpath.native(".", { encoding: "utf8" }, (error, found) => console.log(error, found === here));
  });
});
