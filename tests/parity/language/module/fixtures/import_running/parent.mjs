import { seen } from "./child.mjs";
export * from "./leaf.mjs";
export * as leaf from "./leaf.mjs";
export { Leaf as Renamed } from "./leaf.mjs";
export const x = 1;
console.log("parent runs", seen);
