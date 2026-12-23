export function put(o: any, k: string, v: any) { o[k] = v; }
export function get(o: any, k: string, g: any) { Object.defineProperty(o, k, { get: g, configurable: true }); }
export function drop(o: any, k: string) { return delete o[k]; }
