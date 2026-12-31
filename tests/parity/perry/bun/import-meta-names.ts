// `import.meta.dir`, `.file` and `.path` in a program that imports from Bun.
// The expected output is Bun's own.
import { stringWidth } from "bun";
import { basename, dirname } from "node:path";
import { meta as imported, names } from "./fixtures/import-meta-owner";

declare global {
  interface ImportMeta {
    readonly dir: string;
    readonly file: string;
    readonly path: string;
  }
}

console.log("types:", typeof import.meta.dir, typeof import.meta.file, typeof import.meta.path);
console.log("dir:", import.meta.dir === import.meta.dirname);
console.log("path:", import.meta.path === import.meta.filename);
console.log("file:", import.meta.file, import.meta["file"], import.meta?.file);

const { dir, file, path } = import.meta;
console.log("destructured:", dir === import.meta.dir, file, path === import.meta.path);
const { dir: renamed, ...rest } = import.meta;
console.log("renamed:", renamed === dir, typeof rest);

const meta: any = import.meta;
const key = ["di", "r"].join("");
console.log("object:", meta.dir === dir, meta[key] === dir, meta.file, meta.path === path);
console.log("in:", "dir" in import.meta, "file" in import.meta, "path" in import.meta);
console.log("not in:", "folder" in import.meta);
const keys = Object.keys(import.meta);
console.log("enumerated:", ["dir", "file", "path"].filter((name) => keys.includes(name)).length);

console.log("imported:", names[1], names[0] === dirname(names[2]), basename(names[0]));
console.log("imported object:", imported.dir === names[0], imported.file, imported.path === names[2]);

console.log("bun:", stringWidth("ab"));
