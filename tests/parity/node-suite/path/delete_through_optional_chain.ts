// `delete` through an optional chain removes the method from the built-in namespace.
import path from "node:path";
console.log(delete (path as any)?.posix.join);
try { console.log(path.posix.join("a", "b")); } catch (e: any) { console.log(e.name); }
function strip(p: any) { return delete p?.posix.resolve; }
console.log(strip(path));
try { console.log(path.posix.resolve("a", "b")); } catch (e: any) { console.log(e.name); }
