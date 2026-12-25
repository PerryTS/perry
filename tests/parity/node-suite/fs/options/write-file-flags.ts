import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

// `flag` of writeFile and appendFile is what open() reads: every spelling and
// the numeric bits. A flag that appends must not truncate.
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "write-flags-"));
const file = path.join(dir, "f");
const { O_WRONLY, O_RDWR, O_APPEND, O_CREAT, O_TRUNC, O_EXCL } = fs.constants;
const flags: any[] = [
  "a", "as", "sa", "a+", "as+", "sa+", "ax", "xa", "ax+", "xa+",
  "w", "w+", "wx", "xw", "wx+", "xw+", "r", "rs", "r+", "rs+", "sr+", "nope", 0, null,
  O_WRONLY, O_RDWR, O_WRONLY | O_APPEND, O_WRONLY | O_CREAT | O_APPEND,
  O_WRONLY | O_CREAT | O_TRUNC, O_WRONLY | O_CREAT | O_EXCL,
];
const forms: Record<string, (flag: any) => any> = {
  writeFileSync: (flag) => fs.writeFileSync(file, "new", { flag }),
  appendFileSync: (flag) => fs.appendFileSync(file, "new", { flag }),
  "promises.writeFile": (flag) => fs.promises.writeFile(file, "new", { flag }),
  "promises.appendFile": (flag) => fs.promises.appendFile(file, "new", { flag }),
  "promises.writeFile array": (flag) => fs.promises.writeFile(file, ["n", "ew"], { flag }),
  writeFile: (flag) =>
    new Promise<void>((resolve, reject) =>
      fs.writeFile(file, "new", { flag }, (error) => (error ? reject(error) : resolve())),
    ),
};
const names = Object.entries(fs.constants);
const label = (flag: any) =>
  typeof flag === "number" && flag !== 0
    ? names.filter(([name, bit]) => /^O_(WRONLY|RDWR|APPEND|CREAT|TRUNC|EXCL)$/.test(name) && (flag & bit) === bit).map(([name]) => name).join("|")
    : String(flag);

for (const flag of flags) {
  for (const before of ["old!", undefined]) {
    for (const [form, write] of Object.entries(forms)) {
      fs.rmSync(file, { force: true });
      if (before) fs.writeFileSync(file, before);
      let result = "ok";
      try {
        await write(flag);
      } catch (error: any) {
        result = error.code;
      }
      const after = fs.existsSync(file) ? fs.readFileSync(file, "utf8") : "none";
      console.log(label(flag), before, form, result, after);
    }
  }
}
fs.rmSync(dir, { recursive: true });
