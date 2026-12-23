import "./vars_registry_caller.ts";

export var registry: any;
var total: any;
export function register(name: string) {
  registry = registry || [];
  registry.push({ name });
  total = (total || 0) + 1;
  return registry.length;
}
export function list() { return JSON.stringify([registry, total, block]); }
export function mark(value: any) { block = { value }; }
if (registry) { var block: any; }
