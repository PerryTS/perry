(Math as any).min = 5;
Object.defineProperty(JSON, "parse", { value: undefined, configurable: true });
(globalThis as any).setTimeout = "replaced";
export const loaded = true;
