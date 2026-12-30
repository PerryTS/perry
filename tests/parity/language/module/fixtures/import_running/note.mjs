// The reactions of several imports settle in an order of their own; the lines
// are printed sorted.
const lines = [];
export function note(...parts) { lines.push(parts.join(" ")); }
export function printNotes() { for (const line of lines.sort()) console.log(line); }
