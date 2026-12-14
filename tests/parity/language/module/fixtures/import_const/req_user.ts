import { REQ_KEY } from "./req_key.ts";
export function reqRead(o: any): any { return REQ_KEY + o[REQ_KEY]; }
