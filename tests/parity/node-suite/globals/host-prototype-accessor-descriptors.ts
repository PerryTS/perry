// The accessor functions of host class prototypes, read through
// Object.getOwnPropertyDescriptor: each `get` / `set` is a function, on the
// prototype the program reaches (a module export's `prototype`, a global's,
// the [[Prototype]] of a host object), and calling it gives the property.
import { webcrypto } from "node:crypto";
import { allowedNodeEnvironmentFlags } from "node:process";
import { BroadcastChannel as ModuleBroadcastChannel, Worker } from "node:worker_threads";

function part(holder: any, key: string, which: "get" | "set"): any {
  return (Object.getOwnPropertyDescriptor(holder, key) as any)?.[which];
}

function kind(label: string, f: any): void {
  if (typeof f === "function") {
    console.log(label, "function", f.name, f.length);
  } else {
    console.log(label, typeof f);
  }
}

function outcome(run: () => unknown): string {
  try {
    return String(run());
  } catch (e) {
    return "throws " + (e as Error).name;
  }
}

// BroadcastChannel.prototype.name
const bcProto: any = (ModuleBroadcastChannel as any).prototype;
const bcName = part(bcProto, "name", "get");
kind("BroadcastChannel.prototype name get", bcName);
console.log("same as the global's:", bcProto === (globalThis as any).BroadcastChannel.prototype);
console.log("name set:", typeof part(bcProto, "name", "set"));
const channel = new ModuleBroadcastChannel("host-accessor-fixture");
console.log("name of a channel:", outcome(() => bcName.call(channel)));
channel.close();
const nameDesc = Object.getOwnPropertyDescriptor(bcProto, "name") as any;
console.log("name descriptor:", nameDesc.enumerable, nameDesc.configurable, "value" in nameDesc);

// Worker.prototype.threadId / threadName / resourceLimits
const workerProto: any = (Worker as any).prototype;
for (const key of ["threadId", "threadName", "resourceLimits"]) {
  const getter = part(workerProto, key, "get");
  kind(`Worker.prototype ${key} get`, getter);
  const desc = Object.getOwnPropertyDescriptor(workerProto, key) as any;
  console.log(key, "descriptor:", desc.enumerable, desc.configurable, "value" in desc, typeof desc.set);
}

// Iterator.prototype.constructor
const iteratorProto: any = (Iterator as any).prototype;
const ctorGet = part(iteratorProto, "constructor", "get");
const ctorSet = part(iteratorProto, "constructor", "set");
kind("Iterator.prototype constructor get", ctorGet);
kind("Iterator.prototype constructor set", ctorSet);
console.log("constructor get gives Iterator:", ctorGet.call(iteratorProto) === Iterator);
console.log("constructor set on the prototype:", outcome(() => ctorSet.call(iteratorProto, 1)));

// Crypto.prototype.subtle, through the prototype of the webcrypto object
const cryptoProto: any = Object.getPrototypeOf(webcrypto);
const subtleGet = part(cryptoProto, "subtle", "get");
kind("Crypto.prototype subtle get", subtleGet);
console.log("subtle get gives crypto.subtle:", subtleGet.call(webcrypto) === (webcrypto as any).subtle);
console.log("own keys:", Object.getOwnPropertyNames(cryptoProto).sort().join(","));

// Set.prototype.size, through the prototype chain of a host Set
const flagsProto: any = Object.getPrototypeOf(allowedNodeEnvironmentFlags);
const setProto: any = Object.getPrototypeOf(flagsProto);
const sizeGet = part(setProto, "size", "get");
kind("Set.prototype size get", sizeGet);
console.log("is Set.prototype:", setProto === Set.prototype, flagsProto === Set.prototype);
console.log("size of a Set:", sizeGet.call(new Set([1, 2, 3])));
console.log("size of the flags is a number:", typeof sizeGet.call(allowedNodeEnvironmentFlags));

// Controls: a data property has no getter; Map.prototype.size has one.
kind("Map.prototype size get", part(Map.prototype, "size", "get"));
kind("Map.prototype clear get", part(Map.prototype, "clear", "get"));
kind("BroadcastChannel.prototype close get", part(bcProto, "close", "get"));
