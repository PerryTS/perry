// A Buffer path that is not valid UTF-8 reaches the syscall with its exact
// bytes, as in Node (#16806). Linux file systems take such names; APFS refuses
// them with EILSEQ. Either way every op below must give Node's answer, so each
// line prints the result or the error.
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

const root = fs.mkdtempSync(path.join(os.tmpdir(), "perry-non-utf8-"));
const rootBytes = Buffer.from(root + "/");
const name = (...bytes: number[]) => Buffer.concat([rootBytes, Buffer.from(bytes)]);
const file = name(0x66, 0xff, 0x2e, 0x74); // "f\xff.t"
const moved = name(0x6d, 0xfe); // "m\xfe"
const copy = name(0x63, 0xc3); // "c\xc3" (a truncated sequence)
const dir = name(0x64, 0x80); // "d\x80"
const inner = Buffer.concat([dir, Buffer.from("/inner")]);
const link = name(0x6c, 0xff);
const hard = name(0x68, 0xff);
const missing = name(0x6e, 0xff);

// What is on disk, as hex, so the test sees the exact bytes that landed.
const listing = () =>
  (fs.readdirSync(root, { encoding: "buffer" }) as Buffer[])
    .map((b) => b.toString("hex"))
    .sort()
    .join(",");
const describe = (e: any) =>
  `${e.code} ${e.syscall} ${JSON.stringify(path.basename(String(e.path)))}`;
const run = (label: string, f: () => unknown) => {
  try {
    const out = f();
    console.log(label, out === undefined ? "ok" : out);
  } catch (e: any) {
    console.log(label, describe(e));
  }
};

run("writeFileSync", () => fs.writeFileSync(file, "x"));
console.log("listing", listing());
run("existsSync", () => [fs.existsSync(file), fs.existsSync(missing)]);
run("appendFileSync", () => fs.appendFileSync(file, "yz"));
run("readFileSync", () => fs.readFileSync(file, "utf8"));
run("chmodSync", () => fs.chmodSync(file, 0o600));
run("statSync", () => (fs.statSync(file).mode & 0o777).toString(8));
run("lstatSync", () => fs.lstatSync(file).isFile());
run("chownSync", () => fs.chownSync(file, process.getuid!(), process.getgid!()));
run("utimesSync", () => fs.utimesSync(file, 1000, 2000));
run("truncateSync", () => fs.truncateSync(file, 1));
run("accessSync", () => fs.accessSync(file, fs.constants.R_OK));
run("openSync", () => {
  const fd = fs.openSync(file, "r+");
  fs.writeSync(fd, "q");
  fs.closeSync(fd);
  return fs.readFileSync(file, "utf8");
});
run("copyFileSync", () => fs.copyFileSync(file, copy));
run("renameSync", () => fs.renameSync(file, moved));
run("symlinkSync", () => fs.symlinkSync(moved, link));
run("readlinkSync", () => (fs.readlinkSync(link, { encoding: "buffer" }) as Buffer).equals(moved));
run("readlinkSync latin1", () =>
  path.basename(fs.readlinkSync(link, { encoding: "latin1" }) as string));
run("mkdtempSync", () => {
  const made = fs.mkdtempSync(dir, { encoding: "buffer" }) as Buffer;
  const exact = made.subarray(0, dir.length).equals(dir) && fs.existsSync(made);
  fs.rmdirSync(made);
  return exact;
});
run("linkSync", () => fs.linkSync(moved, hard));
run("mkdirSync", () => fs.mkdirSync(dir));
run("write inner", () => fs.writeFileSync(inner, "in"));
run("readdirSync recursive", () =>
  (fs.readdirSync(root, { encoding: "buffer", recursive: true }) as Buffer[])
    .map((b) => b.toString("hex")).sort().join(","));
run("readdirSync text", () => JSON.stringify(fs.readdirSync(root).sort()));
run("readdirSync dirents", () =>
  JSON.stringify(fs.readdirSync(root, { withFileTypes: true }).map((d) => d.name).sort()));
run("readdirSync recursive dirents", () =>
  JSON.stringify(
    fs.readdirSync(root, { withFileTypes: true, recursive: true }).map((d) => d.name).sort()));
run("opendirSync", () => {
  const handle = fs.opendirSync(root);
  const names: string[] = [];
  for (let d = handle.readSync(); d; d = handle.readSync()) names.push(d.name);
  handle.closeSync();
  return JSON.stringify(names.sort());
});
run("rmdirSync non-empty", () => fs.rmdirSync(dir));
console.log("listing", listing());
run("rmSync dir", () => fs.rmSync(dir, { recursive: true }));
for (const p of [moved, copy, link, hard]) run("unlinkSync", () => fs.unlinkSync(p));
console.log("listing", listing());

// A returned name is decoded from its bytes in the requested encoding. APFS
// takes these names too, so this part checks a success on every platform.
const accented = path.join(root, "accented");
fs.symlinkSync("\u00e9-t", accented);
for (const encoding of ["utf8", "latin1", "ascii", "utf16le", "hex"] as const)
  run(`readlinkSync ${encoding}`, () => JSON.stringify(fs.readlinkSync(accented, { encoding })));
fs.unlinkSync(accented);

// A missing non-UTF-8 path fails like Node, with the lossy text in the error.
run("stat missing", () => fs.statSync(missing));
run("stat throwIfNoEntry", () => String(fs.statSync(missing, { throwIfNoEntry: false })));
run("chmod missing", () => fs.chmodSync(missing, 0o600));
run("unlink missing", () => fs.unlinkSync(missing));
run("rename missing", () => fs.renameSync(missing, moved));
run("utimes missing", () => fs.utimesSync(missing, 1, 1));
run("rm missing", () => fs.rmSync(missing));
run("readFile missing", () => fs.readFileSync(missing));
run("open missing", () => fs.openSync(missing, "r"));

// The callback and promise forms share the same path decoding.
const cbErr = (e: any) => (e ? describe(e) : "ok");
fs.writeFile(file, "cb", (e1) => {
  console.log("writeFile cb", cbErr(e1), listing());
  fs.chmod(file, 0o604, (e2) => {
    console.log("chmod cb", cbErr(e2));
    fs.stat(file, (e3, st) => {
      console.log("stat cb", e3 ? describe(e3) : (st.mode & 0o777).toString(8));
      fs.unlink(file, async (e4) => {
        console.log("unlink cb", cbErr(e4), listing());
        const step = async (label: string, f: () => Promise<unknown>) => {
          try {
            const out = await f();
            console.log(label, out === undefined ? "ok" : out);
          } catch (e: any) {
            console.log(label, describe(e));
          }
        };
        await step("promises.writeFile", () => fs.promises.writeFile(file, "p"));
        await step("promises.chmod", () => fs.promises.chmod(file, 0o640));
        await step("promises.stat", async () => ((await fs.promises.stat(file)).mode & 0o777).toString(8));
        await step("promises.rename", () => fs.promises.rename(file, moved));
        // Node's `realpathSync` walks the path as text and loses the bytes, so
        // only the promise form can give the same answer.
        await step("promises.realpath", async () =>
          ((await fs.promises.realpath(moved, { encoding: "buffer" })) as any as Buffer)
            .subarray(-2)
            .toString("hex"));
        await step("promises.unlink", () => fs.promises.unlink(moved));
        await step("promises.unlink missing", () => fs.promises.unlink(moved));
        console.log("listing", listing());
        fs.rmSync(root, { recursive: true, force: true });
      });
    });
  });
});
