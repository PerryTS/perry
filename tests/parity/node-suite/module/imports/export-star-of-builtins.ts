// `export * from` a node module: named, through a second file, as a namespace.
import { existsSync, statSync as stat, join } from "./fixtures/star-of-builtins.ts";
import { basename, readFileSync, path } from "./fixtures/star-of-star.ts";
import * as all from "./fixtures/star-of-builtins.ts";
console.log(typeof stat(".").size, existsSync("."), join);
console.log(basename("/a/b.txt"), typeof readFileSync, path.join("a", "b"));
console.log(typeof all.statSync, all.join, all.basename === basename, "default" in all, Object.keys(all).includes("mkdirSync"));
const dynamic: any = await import("./fixtures/star-of-builtins.ts");
console.log(dynamic.statSync === stat, dynamic.join, dynamic.default);
// Both modules export `constants`: a name two stars give is in neither.
import * as both from "./fixtures/star-of-fs-and-os.ts";
console.log("constants" in both, typeof both.EOL, typeof both.statSync);
