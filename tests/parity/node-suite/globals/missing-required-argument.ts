// `new URL()`, `atob()`, `btoa()` and `structuredClone()` compile; the call
// throws when it runs, and only when it runs. An explicit `undefined` is an
// argument.
import { URL as ImportedURL } from "node:url";

const report = (name: string, run: () => unknown) => {
  try {
    console.log(name, run());
  } catch (error: any) {
    console.log(name, error.name, error.code, error.message, error instanceof TypeError);
  }
};
const never = process.argv.length > 100;

export function unreached() {
  // @ts-ignore
  return [new URL(), atob(), btoa(), structuredClone()];
}
if (never) unreached();

report("new URL()", () => new (URL as any)());
// @ts-ignore
report("new URL without parentheses", () => new URL);
report("new imported URL()", () => new (ImportedURL as any)());
report("new globalThis.URL()", () => new (globalThis as any).URL());
report("new URL(undefined)", () => new (URL as any)(undefined));
report("Reflect.construct(URL, [])", () => Reflect.construct(URL, []));
report("atob()", () => (atob as any)());
report("atob(undefined)", () => (atob as any)(undefined));
report("btoa()", () => (btoa as any)());
report("btoa(undefined)", () => (btoa as any)(undefined));
report("structuredClone()", () => (structuredClone as any)());
report("structuredClone(undefined)", () => (structuredClone as any)(undefined));

const values: any = { atob, btoa, structuredClone, URL };
for (const name of ["atob", "btoa", "structuredClone"]) {
  report(`${name} as a value`, () => values[name]());
  report(`${name} as a value, three arguments`, () => JSON.stringify(values[name]("YWJj", undefined, 3)));
  console.log(name, values[name].length, values[name].name);
}
report("URL as a value", () => new values.URL());

class Sub extends URL {
  constructor() {
    // @ts-ignore
    super();
  }
}
report("super() of URL", () => new Sub());
