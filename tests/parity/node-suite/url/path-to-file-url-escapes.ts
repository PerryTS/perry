import { pathToFileURL, fileURLToPath } from "node:url";
let s = "";
for (let i = 32; i < 127; i++) if (i !== 47 && i !== 92) s += "a" + String.fromCharCode(i);
console.log(pathToFileURL("/x/" + s + "z").pathname.replace(/^\/[A-Z]:/, ""));
console.log(pathToFileURL("/x/\u00e9 \u{1F600}\t\n\r%25").href.replace(/\/[A-Z]:/, ""));
const p = pathToFileURL("/x/a(b)+@=$?#c");
console.log(p.search, p.hash, fileURLToPath(p).replace(/^[A-Z]:/, "").replaceAll("\\", "/"));
