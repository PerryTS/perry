const fs = require("node:fs");
const missing = "/perry-no-such-file";
const original = fs.readFileSync;
fs.readFileSync = function (...a: any[]) {
  console.log("in", this === fs);
  return original.apply(this, a);
};
for (const read of [
  () => fs.readFileSync(missing),
  () => require("fs").readFileSync(missing),
]) {
  try {
    read();
  } catch (e: any) {
    console.log(e.code);
  }
}
