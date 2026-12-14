import { ROUTE_KEY } from "./route_key.ts";
export function render(o: any): any { return "early " + ROUTE_KEY + " " + o[ROUTE_KEY]; }
