import crypto from "node:crypto";
import * as ns from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import os from "node:os";
import util from "node:util";

console.log(Object.getPrototypeOf(crypto) === Object.prototype, crypto.__proto__ === Object.prototype);
console.log(Object.getPrototypeOf(ns) === null, ns.__proto__ === undefined);
console.log(fs.__proto__ === Object.prototype, path.__proto__ === Object.prototype);
console.log(os.__proto__ === Object.prototype, util.__proto__ === Object.prototype);
const parent = Object.create(Object.prototype, {
  inherited: { get() { return this === crypto; } },
});
Object.setPrototypeOf(crypto, parent);
console.log(crypto.inherited, crypto.__proto__ === parent, Object.getPrototypeOf(crypto) === parent);
