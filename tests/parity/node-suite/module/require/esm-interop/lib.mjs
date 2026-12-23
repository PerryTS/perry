export let count = 0;
export const bump = () => { count++; };
export const name = "lib";
export default function main() { return "main"; }
export * from "./star.mjs";
