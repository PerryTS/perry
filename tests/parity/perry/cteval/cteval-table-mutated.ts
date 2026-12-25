import { WIDTHS, GRID, NAMES } from "./fixtures/table.ts";
// The importer writes the table after init; every holder sees the writes.
WIDTHS[2] = 200;
GRID[0][1] = 20;
GRID[2].push(5, 6, 7, 8, 9, 10, 11, 12);
GRID.push([99]);
const extra: any = GRID;
extra.note = { born: "late" };
NAMES.length = 2;
const keep: any[] = [];
for (let i = 0; i < 20000; i++) keep.push({ i, s: "x" + i });
GRID[1].push(keep.length);
console.log(Array.from(WIDTHS).join(","), JSON.stringify(GRID), extra.note.born, NAMES.join("|"), keep.length);
