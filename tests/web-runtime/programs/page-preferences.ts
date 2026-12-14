import { preferencesGet, preferencesSet } from "perry/system";

const show = (value: unknown) => `${typeof value}:${JSON.stringify(value)}`;
console.log(`old ${show(preferencesGet("old"))}`);
preferencesSet("size", 3);
preferencesSet("__pn_size", "big");
preferencesSet("marked", "\u0001n5");
console.log(`size ${show(preferencesGet("size"))}`);
console.log(`__pn_size ${show(preferencesGet("__pn_size"))}`);
console.log(`marked ${show(preferencesGet("marked"))}`);
