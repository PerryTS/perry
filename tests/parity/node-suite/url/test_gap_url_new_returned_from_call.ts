// A `new URL(...)` / `new URLSearchParams(...)` that a function returns
// reaches its callers (NXINTERP2): the callee runs as a summary instance per
// caller, and the birth is the instance's too. Next.js `parseUrl`: built in a
// `try`, returned, tested for truthiness (`if (!parsedUrl) return;`).
function parseUrl(url: string): URL | undefined {
  let parsed: URL | undefined = undefined;
  try {
    parsed = new URL(url, "http://n");
  } catch {}
  return parsed;
}
function parseReqUrl(url: string) {
  const parsedUrl = parseUrl(url);
  if (!parsedUrl) {
    return undefined;
  }
  const query: Record<string, string | string[]> = {};
  for (const key of parsedUrl.searchParams.keys()) {
    const values = parsedUrl.searchParams.getAll(key);
    query[key] = values.length > 1 ? values : values[0];
  }
  return { query, pathname: parsedUrl.pathname, href: `${parsedUrl.pathname}${parsedUrl.search}${parsedUrl.hash}` };
}
for (const u of ["/", "/api/hello?name=perry", "/list?a=1&a=2#h", "http://[bad"]) {
  console.log(JSON.stringify(parseReqUrl(u)));
}
function withFinally(url: string): URL | undefined {
  let p: URL | undefined = undefined;
  try {
    p = new URL(url, "http://n");
  } finally {
  }
  return p;
}
const w = withFinally("/x");
console.log(!w, w ? w.href : "none");
function params(s: string): URLSearchParams | null {
  let q: URLSearchParams | null = null;
  try {
    q = new URLSearchParams(s);
  } catch {}
  return q;
}
const q = params("a=1&b=2");
console.log(!q, q ? q.get("b") : "none");
