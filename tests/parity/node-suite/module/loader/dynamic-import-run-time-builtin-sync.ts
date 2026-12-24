// The exports of a builtin's module namespace keep the values of the first
// import, static or not, until syncBuiltinESMExports().
import { syncBuiltinESMExports } from "node:module";
import osDefault from "node:os";

const load = (id: string): Promise<any> => import(["node", id].join(":"));
const loadModule = (process as any).getBuiltinModule;

// The static import of node:os came first: the original.
const hostname = osDefault.hostname;
const otherHostname = () => "h";
(osDefault as any).hostname = otherHostname;
const osNamespace = await load("os");
console.log("static import first", osNamespace.hostname === hostname, osNamespace.default.hostname === otherHostname);

// No import came before the replacement: the replacement.
const urlModule = loadModule("url");
const urlFormat = urlModule.format;
const otherFormat = () => "f";
urlModule.format = otherFormat;
const urlNamespace = await load("url");
console.log("no import first", urlNamespace.format === otherFormat);

const fsNamespace = await load("fs");
const fsModule = loadModule("fs");
const existsSync = fsNamespace.existsSync;
const otherExistsSync = () => true;
fsModule.existsSync = otherExistsSync;
console.log("before sync", fsNamespace.existsSync === existsSync, fsNamespace.default.existsSync === otherExistsSync);
console.log("import again", (await load("fs")).existsSync === existsSync);

syncBuiltinESMExports();
console.log("after sync", fsNamespace.existsSync === otherExistsSync, osNamespace.hostname === otherHostname);
const { existsSync: taken } = fsNamespace;
console.log(taken === otherExistsSync, { ...fsNamespace }.existsSync === otherExistsSync, fsNamespace.existsSync("/no/such/file"));
const descriptor = Object.getOwnPropertyDescriptor(fsNamespace, "existsSync")!;
console.log(typeof descriptor.value, descriptor.writable, descriptor.enumerable, descriptor.configurable);

fsModule.existsSync = existsSync;
(osDefault as any).hostname = hostname;
urlModule.format = urlFormat;
console.log("restored, no sync", fsNamespace.existsSync === otherExistsSync);
syncBuiltinESMExports();
console.log("restored", fsNamespace.existsSync === existsSync, osNamespace.hostname === hostname, urlNamespace.format === urlFormat);

// A name the module does not export gets no export.
const count = Object.keys(fsNamespace).length;
fsModule.added = 1;
syncBuiltinESMExports();
console.log("added", "added" in fsNamespace, Object.keys(fsNamespace).length === count);
delete fsModule.added;
