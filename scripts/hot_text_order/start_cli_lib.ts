// A module the CLI imports: classes, a registry and helpers built at module
// start, as an application's modules do.
export const VERSION = "1.4.2";

export interface Command { name: string; summary: string; run(args: string[]): number }

export class Registry {
  private commands = new Map<string, Command>();
  add(command: Command): this { this.commands.set(command.name, command); return this; }
  get(name: string): Command | undefined { return this.commands.get(name); }
  names(): string[] { return [...this.commands.keys()].sort(); }
}

export function formatTable(rows: [string, string][]): string {
  const width = Math.max(...rows.map(([k]) => k.length));
  return rows.map(([k, v]) => `${k.padEnd(width)}  ${v}`).join("\n");
}

export const defaults = Object.freeze({ color: true, retries: 3, model: "default", tags: ["a", "b"] });
