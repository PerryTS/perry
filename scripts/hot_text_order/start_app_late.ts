// A module the application imports on demand.
export function render(lines: string[]): string { return lines.map((l, i) => `${String(i + 1).padStart(2)} ${l}`).join("\n"); }
