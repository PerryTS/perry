// The path of an error is the one that Node hands to the system: resolved on
// Windows, as the program wrote it elsewhere.
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perry-error-path-"));
const slashed = dir.replaceAll("\\", "/");
const shown = (text: string | undefined) => text?.replaceAll(dir, "<D>").replaceAll(slashed, "<d>").replaceAll(process.cwd(), "<cwd>");
const report = (name: string, run: () => unknown) => {
  try {
    run();
    console.log(name, "no error");
  } catch (error) {
    const { code, syscall, path, dest, message } = error as NodeJS.ErrnoException & { dest?: string };
    console.log(name, code, syscall, shown(path), shown(dest), shown(message));
  }
};

const missing = `${slashed}/no/x`;
report("read", () => fs.readFileSync(missing));
report("stat", () => fs.statSync(`${slashed}//no/../y/./z`));
report("relative", () => fs.statSync("./no/../missing-file"));
report("readdir", () => fs.readdirSync(missing));
report("mkdir", () => fs.mkdirSync(missing));
report("access", () => fs.accessSync(missing));
report("chmod", () => fs.chmodSync(missing, 0o600));
report("utimes", () => fs.utimesSync(missing, 1, 2));
report("rename", () => fs.renameSync(missing, `${slashed}/no/y`));
report("copy", () => fs.copyFileSync(missing, `${slashed}/no/y`));
report("symlink", () => fs.symlinkSync("some/target", missing));
report("mkdtemp", () => fs.mkdtempSync(missing));
fs.rmSync(dir, { recursive: true });
