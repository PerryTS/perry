export let early = "nothing";
try {
  early = "value " + (globalThis as any).loadNow("./import_const_late.ts").late();
} catch (e) {
  early = "threw " + (e instanceof Error);
}
export const EARLY_KEY = "early key";
