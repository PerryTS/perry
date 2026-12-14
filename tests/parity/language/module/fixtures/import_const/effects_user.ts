import { USED } from "./effects.ts";
console.log("effects_user.ts runs", (globalThis as any).importConstSteps.length);
export const read = () => USED;
