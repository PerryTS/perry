// A node:sqlite database made on first use and kept, through every import
// form: every later call returns the same handle.
import { DatabaseSync } from "node:sqlite";
import * as sqlite from "node:sqlite";
import { createRequire } from "node:module";

const required: any = createRequire(import.meta.url)("node:sqlite");

let named: any;
let namedOpened = 0;
function getNamed(): any {
  if (!named) {
    named = new DatabaseSync(":memory:");
    namedOpened++;
  }
  return named;
}

let viaNamespace: any;
let namespaceOpened = 0;
function getNamespace(): any {
  if (!viaNamespace) {
    viaNamespace = new (sqlite as any).DatabaseSync(":memory:");
    namespaceOpened++;
  }
  return viaNamespace;
}

let viaRequire: any;
let requireOpened = 0;
function getRequire(): any {
  if (!viaRequire) {
    viaRequire = new required.DatabaseSync(":memory:");
    requireOpened++;
  }
  return viaRequire;
}

for (const get of [getNamed, getNamespace, getRequire]) {
  get().exec("create table t (a integer)");
  get().exec("insert into t values (7)");
  console.log("rows", get().prepare("select a from t").all().length);
}
console.log("opened", namedOpened, namespaceOpened, requireOpened);
