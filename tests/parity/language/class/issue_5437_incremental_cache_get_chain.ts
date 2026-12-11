// Regression test for #5437 (Next.js `context.incrementalCache.get(...)` wall).
class IncrementalCache {
  async get(cacheKey: string, ctx: { kind: string }): Promise<string> {
    return "IC.get(" + cacheKey + "," + ctx.kind + ")";
  }
}

// Sibling `get` implementors with differing arity, including a ...rest one, so
// the dynamic-dispatch tower has multiple cases (the shape that made the
// rest-bundle collapse every case pre-#5622).
class WithRest {
  get(...r: any[]): string { return "rest:" + r.length; }
}
class OneArg {
  get(a: any): string { return "one:" + String(a); }
}

class ResponseCache {
  // 3-arg async method; 3rd param `context` MUST survive dispatch (pre-#5622 it
  // read 0.0 → `const { incrementalCache } = context` off a number).
  async get(key: string, gen: number, context: any): Promise<string> {
    const { incrementalCache } = context;
    const r = await incrementalCache.get(key, { kind: "APP" });
    return "handleGet[" + r + "]";
  }
}

function pickGetter(n: number): any {
  if (n === 0) return new WithRest();
  if (n === 1) return new ResponseCache();
  return new OneArg();
}

async function main() {
  const f: any = pickGetter(1);
  const ic: any = new IncrementalCache();
  // 3rd positional arg = object literal carrying the IncrementalCache instance.
  const out = await f.get("k1", 7, { routeKind: "APP", incrementalCache: ic, waitUntil: null });
  console.log(out);
  // Exercise the rest + one-arg siblings so the tower keeps >1 implementor.
  console.log(pickGetter(0).get(1, 2, 3));
  console.log(pickGetter(2).get(9, 9, 9));
}
main();
