export const table = new Uint8Array(16);
for (let i = 0; i < table.length; i++) table[i] = i + 1;
await new Promise<void>((r) => setTimeout(r, 1));
let s = 0;
for (let i = 0; i < 16; i++) s += table[i] ?? 100;
export const total = s;
