export let early = "nothing";
try {
  early = "value " + (globalThis as any).loadNow("./hidden_user.ts").hiddenRead({});
} catch (e) {
  early = "threw " + (e instanceof Error);
}
export const HIDDEN_KEY = "hidden key";
