// Fixture of language/error/throw-across-frames.ts: module init throws from a frame below
// the module body.
function initHelper(): never {
  throw new Error("module init failed");
}
export const value: number = initHelper();
