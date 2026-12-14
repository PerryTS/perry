console.log("throws.ts runs");
export const BEFORE = "before";
if (globalThis !== undefined) throw new Error("exporter failed");
export const NEVER = "never";
