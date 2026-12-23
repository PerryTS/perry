// syncBuiltinESMExports() copies every replacement to its ESM cell, also when
// the program has not read that member yet, and a later write waits for the
// next call.
import fs from "node:fs";
import * as fsNs from "node:fs";
import { syncBuiltinESMExports } from "node:module";
import os from "node:os";
import * as osNs from "node:os";
import path, { basename } from "node:path";
import * as pathNs from "node:path";

const join = path.join;
(fs as any).existsSync = () => "first";
(path as any).notAnExport = () => "added";
(path as any).join = () => "join";
(path as any).basename = () => "basename";
(os as any).platform = () => "platform";
syncBuiltinESMExports();
(fs as any).existsSync = () => "second";
(path as any).join = join;
console.log(fsNs.existsSync("/perry-no-such-file"));
console.log(pathNs.join("a", "b"), basename("/x/y"), osNs.platform());
console.log(typeof (pathNs as any).notAnExport);
syncBuiltinESMExports();
console.log(fsNs.existsSync("/perry-no-such-file"), pathNs.join("a", "b"));
