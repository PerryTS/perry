// #15733: every way to ask for a KeyObject's type agrees, and a key keeps its
// identity (and an ordinary string never gains one) across collections.
import * as crypto from "node:crypto";

const { publicKey, privateKey } = crypto.generateKeyPairSync("ed25519");
console.log(typeof publicKey, typeof publicKey === "string", typeof publicKey !== "string", typeof publicKey === "object");

function branch(value: any): string {
  if (typeof value === "string") return "string";
  if ("object" === typeof value) return "object";
  return "other";
}
function bySwitch(value: any): string {
  switch (typeof value) {
    case "string": return "string";
    case "object": return "object";
    default: return "other";
  }
}
const heapString = "an ordinary string long enough for the heap";
for (const value of [publicKey, privateKey, heapString, "short", "", 1, undefined, null]) {
  console.log(branch(value), bySwitch(value));
}
console.log([publicKey, "s", heapString].filter((value) => typeof value === "string").length);

const keys: any[] = [];
for (let i = 0; i < 20; i++) keys.push(crypto.generateKeyPairSync("ed25519"));
for (let i = 0; i < 2000; i++) crypto.generateKeyPairSync("ed25519");
let misread = 0;
let recent: string[] = [];
for (let i = 0; i < 400000; i++) {
  const text = "plain string " + i + " " + "x".repeat(40 + (i % 50));
  if (typeof text !== "string" || typeof (text as any) === "object") misread++;
  recent.push(text);
  if (recent.length > 5000) {
    for (const value of recent as any[]) if (branch(value) !== "string" || bySwitch(value) !== "string") misread++;
    recent = [];
  }
}
console.log("plain strings misread:", misread);
console.log("keys kept:", keys.filter((pair) => pair.publicKey.type === "public" && typeof pair.privateKey === "object").length);
