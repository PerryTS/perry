// A variable export is read through a getter. Its value need not be callable.
import { ARGS, CONT, LIMIT, ZERO as alias } from "./fixtures/import_const/keys.ts";

function attempt(f: () => unknown) {
  try {
    console.log("returned", f());
  } catch (e: any) {
    console.log(e.name, e.message);
  }
}

attempt(() => (ARGS as any)());
attempt(() => new (LIMIT as any)());
attempt(() => (ARGS as any)?.());
attempt(() => (ARGS as any)`tag`);
attempt(() => (alias as any)(console.log("argument before throw")));

const lit: any = { [CONT]: 2 };
attempt(() => lit[CONT]());
delete lit[CONT];
attempt(() => lit[CONT]());

const s = "x";
attempt(() => (s as any)());
try {
  (s as any)();
} catch (e: any) {
  console.log(e.name, e.message);
}
