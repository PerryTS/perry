import { createRequire } from "node:module";
const make = createRequire(import.meta.url);
export let made = "nothing";
try { made = "value " + make("./made_user.ts").madeRead({}); } catch (e) { made = "threw " + (e instanceof Error); }
export const MADE_KEY = "made key";
