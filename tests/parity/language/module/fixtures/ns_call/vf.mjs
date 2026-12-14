export const unusedA = 1;
export function unusedB() { return 2 }
const inner = function () { return Object.keys(this).join() };
export { inner as viaInner };
export const viaCond = globalThis.process ? function () { return Object.keys(this).join() } : null;
