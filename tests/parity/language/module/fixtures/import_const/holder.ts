import { FIELD } from "./holder_key.ts";
import { ARGS as HIDDEN } from "./keys.ts";
export class Holder {
  v = { field: 1, args: 2, right: 3 } as any;
  pick(): number { return this.v[FIELD]; }
  name(): string { return FIELD; }
  hiddenName(): string { return HIDDEN; }
}
