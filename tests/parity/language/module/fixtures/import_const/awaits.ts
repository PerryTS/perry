console.log("awaits.ts starts");
await new Promise<void>((r) => setTimeout(r, 1));
export const AFTER = "after await";
console.log("awaits.ts ends");
