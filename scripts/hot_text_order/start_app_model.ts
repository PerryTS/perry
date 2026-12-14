// The application's model: a class hierarchy with statics, accessors and
// private state, and a registry built while the module starts.
export abstract class Entity {
  static count = 0;
  readonly id: number;
  #tags = new Set<string>();
  constructor(readonly kind: string) { this.id = ++Entity.count; }
  tag(t: string): this { this.#tags.add(t); return this; }
  get tags(): string[] { return [...this.#tags]; }
  abstract summary(): string;
  static reset(): void { Entity.count = 0; }
}
export class Session extends Entity {
  messages: { role: string; text: string }[] = [];
  constructor(readonly title: string) { super("session"); }
  add(role: string, text: string): void { this.messages.push({ role, text }); }
  summary(): string { return `${this.title} (${this.messages.length})`; }
}
export class Provider extends Entity {
  constructor(readonly name: string, readonly models: readonly string[]) { super("provider"); }
  summary(): string { return `${this.name}: ${this.models.join("/")}`; }
  static parse(spec: string): Provider { const [name, rest = ""] = spec.split(":"); return new Provider(name, rest.split(",").filter(Boolean)); }
}
export const providers = new Map<string, Provider>(
  ["local:small,large", "remote:fast"].map((spec) => { const p = Provider.parse(spec); return [p.name, p] as const; }),
);
export enum Level { Quiet, Normal, Verbose }
