import { BEFORE, NEVER } from "./throws.ts";
(globalThis as any).leaked = () => [BEFORE, NEVER];
console.log("throws_user.ts must not run");
export const value = () => [BEFORE, NEVER];
