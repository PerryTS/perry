// enumerable: false on a member of a builtin module hides it from every
// enumeration, and the member itself stays.
import path from "node:path";
import os from "node:os";
import fs from "node:fs";
import * as osNamespace from "node:os";

function show(label: string, object: any, key: string) {
  const { [key]: taken, ...rest } = object;
  const { constants, ...others } = object;
  const inLoop: string[] = [];
  for (const name in object) inLoop.push(name);
  console.log(label, key, [
    Object.keys(object).includes(key), Object.entries(object).some(([name]) => name === key),
    key in { ...object }, key in Object.assign({}, object), key in others, inLoop.includes(key),
    object.propertyIsEnumerable(key), Object.getOwnPropertyDescriptor(object, key)?.enumerable,
  ].join(" "), "|", key in rest, Object.getOwnPropertyNames(object).includes(key), Reflect.ownKeys(object).includes(key),
    Object.hasOwn(object, key), key in object, typeof object[key]);
}

const p: any = path;
const count = Object.keys(p).length;
show("born", p, "sep");
Object.defineProperty(p, "sep", { ...Object.getOwnPropertyDescriptor(p, "sep")!, enumerable: false });
show("hidden", p, "sep");
console.log(count - Object.keys(p).length, Object.values(p).length === Object.keys(p).length);
Object.defineProperty(p, "sep", { enumerable: true });
show("shown", p, "sep");
Object.defineProperty(p, "sep", { enumerable: false });
p.sep = "|";
show("assigned", p, "sep");
delete p.sep;
show("deleted", p, "sep");
p.sep = "/";
show("added again", p, "sep");

Object.defineProperty(p, "basename", { value: p.basename, enumerable: false });
show("function", p, "basename");
console.log(path.basename("/a/b.txt"), path.basename === p.basename);
Object.defineProperty(p, "added", { value: 1, enumerable: false, configurable: true });
show("added", p, "added");

// The default export and the module namespace are two objects.
Object.defineProperty(os, "EOL", { enumerable: false });
show("default", os, "EOL");
console.log(Object.keys(osNamespace).includes("EOL"), JSON.stringify(os.EOL));
Object.defineProperty(fs, "readFileSync", { enumerable: false });
show("fs", fs, "readFileSync");

// A new property without a value, or with an accessor.
function added(key: string) {
  const object: any = os;
  const { [key]: value, ...rest } = object;
  console.log(key, value, Object.hasOwn(object, key), key in object, Object.keys(object).includes(key),
    Object.getOwnPropertyNames(object).includes(key), key in { ...object }, key in rest,
    JSON.stringify(Object.getOwnPropertyDescriptor(object, key)), typeof Object.getOwnPropertyDescriptor(object, key)?.get);
}
Object.defineProperty(os, "accessor", { get: () => 5, enumerable: true, configurable: true });
added("accessor");
Object.defineProperty(os, "accessor", { enumerable: false });
added("accessor");
Object.defineProperty(os, "accessor", { value: 7 });
added("accessor");
delete (os as any).accessor;
added("accessor");
Object.defineProperty(os, "hiddenAccessor", { get: () => 1 });
added("hiddenAccessor");
Object.defineProperty(os, "empty", { enumerable: true, configurable: true });
added("empty");
Object.defineProperty(os, "bare", {});
added("bare");
Object.defineProperty(os, "platform", { get: () => () => "mine", enumerable: true, configurable: true });
console.log((os as any).platform(), Object.keys(os).includes("platform"), typeof Object.getOwnPropertyDescriptor(os, "platform")!.get);

// A member that Node does not let anyone redefine keeps its attributes.
import buffer from "node:buffer";
import crypto from "node:crypto";
import events from "node:events";
import perf from "node:perf_hooks";
import tls from "node:tls";
import vm from "node:vm";
import zlib from "node:zlib";
function fixed(name: string, object: any, key: string) {
  const attempt = (descriptor: any) => {
    try { Object.defineProperty(object, key, descriptor); return "defined"; } catch (error: any) { return error.name; }
  };
  const before = typeof object[key];
  console.log(name, key, attempt({ enumerable: false }), attempt({ configurable: true }), attempt({ enumerable: true }),
    Reflect.defineProperty(object, key, { enumerable: false }), Object.keys(object).includes(key),
    object.propertyIsEnumerable(key), Object.getOwnPropertyDescriptor(object, key)!.enumerable,
    Object.getOwnPropertyDescriptor(object, key)!.configurable, typeof object[key] === before);
}
fixed("fs", fs, "constants");
fixed("os", os, "constants");
fixed("crypto", crypto, "constants");
fixed("crypto", crypto, "webcrypto");
fixed("crypto", crypto, "subtle");
fixed("buffer", buffer, "constants");
fixed("perf_hooks", perf, "constants");
fixed("zlib", zlib, "constants");
fixed("events", events, "defaultMaxListeners");
fixed("tls", tls, "rootCertificates");
for (const object of [fs, os, crypto, buffer, perf, zlib] as any[]) {
  Object.defineProperty(object, "constants", { value: object.constants });
  console.log(Object.keys(object).includes("constants"), typeof object.constants);
}
Object.defineProperty(vm, "Script", { enumerable: false });
show("vm", vm, "Script");

import constants from "node:constants";
import util from "node:util";
import types from "node:util/types";
fixed("util/types", types, "isKeyObject");
fixed("util.types", util.types, "isCryptoKey");
fixed("constants", constants, "SIGINT");
Object.defineProperty(constants, "SIGINT", { value: constants.SIGINT });
Object.defineProperty(types, "isDate", { enumerable: false });
show("types", types, "isDate");

// An accessor made a data property without a value holds undefined, not the
// value from before the accessor.
Object.defineProperty(os, "extra", { value: 7, configurable: true, enumerable: true });
Object.defineProperty(os, "extra", { get: () => 5 });
added("extra");
Object.defineProperty(os, "extra", { writable: true });
added("extra");

// A refused delete keeps the member.
function refused(key: string) {
  const object: any = os;
  let thrown = "";
  try { delete object[key]; } catch (error: any) { thrown = error.name; }
  console.log("refused", key, Reflect.deleteProperty(object, key), Reflect.deleteProperty(new Proxy(object, {}), key), thrown,
    typeof object[key]);
  added(key);
}
Object.defineProperty(os, "kept", { value: 7 });
refused("kept");
Object.defineProperty(os, "keptAccessor", { get: () => 5, enumerable: true });
refused("keptAccessor");
Object.defineProperty(os, "endianness", { value: 1, configurable: false });
refused("endianness");

// A getter in the form that a compiled re-export uses obeys the same rules.
try { Object.defineProperty(os, "constants", { enumerable: true, get: () => 1 }); } catch (error: any) { console.log(error.name); }
console.log(typeof os.constants);
Object.defineProperty(os, "hostname", { enumerable: true, get: () => () => "host" });
console.log(os.hostname(), Object.keys(os).includes("hostname"), Object.getOwnPropertyDescriptor(os, "hostname")!.configurable);

// An accessor of fs stays one until a definition or a delete replaces it.
const files: any = fs;
function kind(label: string, key: string) {
  const { get, set, value, ...attributes }: any = Object.getOwnPropertyDescriptor(files, key) ?? {};
  console.log(label, key, typeof get, typeof set, typeof value === "function" ? "function" : value, JSON.stringify(attributes),
    typeof files[key], Object.keys(files).includes(key));
}
kind("born", "ReadStream");
Object.defineProperty(files, "ReadStream", { enumerable: false });
kind("hidden", "ReadStream");
Object.defineProperty(files, "ReadStream", { value: 1 });
kind("value", "ReadStream");
Object.defineProperty(files, "ReadStream", { writable: true });
kind("writable", "ReadStream");
Object.defineProperty(files, "WriteStream", { writable: true });
kind("no value", "WriteStream");
Object.defineProperty(files, "Utf8Stream", { get: () => 9 });
kind("getter", "Utf8Stream");
Object.defineProperty(files, "Utf8Stream", { value: 10 });
kind("getter to value", "Utf8Stream");
files.FileWriteStream = 7;
kind("assigned", "FileWriteStream");
delete files.FileWriteStream;
kind("deleted", "FileWriteStream");
files.FileWriteStream = 8;
kind("assigned after delete", "FileWriteStream");

// A key that is no valid UTF-16 is not the empty key.
const system: any = os;
Object.defineProperty(system, "\uD800", { get: () => 5, configurable: true, enumerable: true });
Object.defineProperty(system, "", { value: 7, configurable: true });
Object.defineProperty(system, "\uD800", { writable: true });
system["\uDC01"] = 8;
console.log(system[""], system["\uD800"], system["\uDC01"], Object.hasOwn(system, "\uD800"), "\uD801" in system);
