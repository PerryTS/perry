// A generic helper that takes a T-typed fallback is monomorphized per object
// type argument. The clone bodies hold direct builtin-namespace calls
// (JSON.parse, Math.max, Object.keys); each copy must behave like the
// original body for every instantiation.

function readJson<T>(text: string, fallback: T): T {
  try {
    return JSON.parse(text) as T;
  } catch {
    return fallback;
  }
}

function widest<T>(items: T[], width: (item: T) => number): number {
  let best = 0;
  for (const item of items) best = Math.max(best, width(item));
  return best;
}

function keysOf<T>(value: T): string {
  return Object.keys(value as object).join(",");
}

interface Config {
  name: string;
  size: number;
}
interface Auth {
  token: string;
}

const config = readJson<Config>("{\"name\":\"app\",\"size\":3}", { name: "none", size: 0 });
console.log(config.name, config.size);
const fallbackConfig = readJson<Config>("not json", { name: "none", size: 0 });
console.log(fallbackConfig.name, fallbackConfig.size);
const auth = readJson<Auth>("{\"token\":\"t1\"}", { token: "" });
console.log(auth.token);
const anyValue = readJson<any>("[1,2,3]", null);
console.log(anyValue.length, anyValue[2]);
const num = readJson<number>("42", 0);
console.log(num + 1);

console.log(widest<Config>([config, fallbackConfig], (c) => c.size));
console.log(widest<string>(["a", "abcd", "ab"], (s) => s.length));
console.log(keysOf<Config>(config));
console.log(keysOf<Auth>(auth));
