// A deferred writeFile / appendFile uses the options it was called with:
// changing the options object after the call does not alter the write.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perry-15752-"));
const file = (name: string) => path.join(dir, name);
const read = (name: string) => fs.readFileSync(file(name), "utf8");
const callback = (resolve: () => void) => (err: unknown) => {
  if (err) console.log("unexpected", err);
  resolve();
};

fs.writeFileSync(file("cb-flag"), "OLD");
const cbFlag: any = { flag: "a" };
const cbFlagDone = new Promise<void>((resolve) =>
  fs.writeFile(file("cb-flag"), "X", cbFlag, callback(resolve)),
);
cbFlag.flag = "w";

fs.writeFileSync(file("append-flag"), "OLD");
const appendFlag: any = { flag: "a" };
const appendFlagDone = new Promise<void>((resolve) =>
  fs.appendFile(file("append-flag"), "X", appendFlag, callback(resolve)),
);
appendFlag.flag = "w";

const cbEncoding: any = { encoding: "hex" };
const cbEncodingDone = new Promise<void>((resolve) =>
  fs.writeFile(file("cb-encoding"), "4142", cbEncoding, callback(resolve)),
);
cbEncoding.encoding = "utf8";

fs.writeFileSync(file("promise-flag"), "OLD");
const promiseFlag: any = { flag: "a" };
const promiseFlagDone = fs.promises.writeFile(file("promise-flag"), "X", promiseFlag);
promiseFlag.flag = "w";

const promiseMode: any = { mode: 0o600 };
const promiseModeDone = fs.promises.writeFile(file("promise-mode"), "X", promiseMode);
promiseMode.mode = "not a mode";

Promise.all([cbFlagDone, appendFlagDone, cbEncodingDone, promiseFlagDone, promiseModeDone]).then(
  () => {
    console.log("cb flag", read("cb-flag"));
    console.log("append flag", read("append-flag"));
    console.log("cb encoding", read("cb-encoding"));
    console.log("promise flag", read("promise-flag"));
    console.log("promise mode", (fs.statSync(file("promise-mode")).mode & 0o777).toString(8));
    fs.rmSync(dir, { recursive: true, force: true });
  },
);
