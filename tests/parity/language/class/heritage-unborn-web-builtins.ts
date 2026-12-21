// R-HERITAGE-UNBORN: top-level classes extending web builtins, defined before
// the program reads any global. Every family constructs through its own
// constructor; Map and Set are controls.
class U extends URL {}
class H extends Headers {}
class F extends FormData {}
class TE extends TextEncoder {}
class TD extends TextDecoder {}
class AC extends AbortController {}
class B extends Blob {}
class R extends Response {}
class ET extends EventTarget {}
class USP extends URLSearchParams {}
class M extends Map<number, number> {}
class S extends Set<number> {}

function t(name: string, ctor: any, f: () => any) {
  try {
    console.log(name, f(), Object.getPrototypeOf(ctor.prototype) !== Object.prototype);
  } catch (e: any) {
    console.log(name, "THROW", e && e.constructor && e.constructor.name, e && e.message);
  }
}

t("URL", U, () => {
  const u = new U("https://a.b/c?d=1");
  return [u.pathname, u.searchParams.get("d"), u instanceof URL, u instanceof U].join(" ");
});
t("Headers", H, () => {
  const h = new H({ a: "1" });
  h.append("b", "2");
  return [h.get("a"), h.get("b"), h instanceof Headers, h instanceof H].join(" ");
});
t("FormData", F, () => {
  const f = new F();
  return [f instanceof FormData, f instanceof F].join(" ");
});
t("TextEncoder", TE, () => {
  const x = new TE();
  return [x.encode("ab").length, x.encoding, x instanceof TextEncoder, x instanceof TE].join(" ");
});
t("TextDecoder", TD, () => {
  const x = new TD();
  return [x.decode(new Uint8Array([104, 105])), x.encoding, x instanceof TextDecoder, x instanceof TD].join(" ");
});
t("AbortController", AC, () => {
  const x = new AC();
  const before = x.signal.aborted;
  x.abort();
  return [before, x.signal.aborted, x instanceof AbortController, x instanceof AC].join(" ");
});
t("Blob", B, () => {
  const x = new B(["abc"]);
  return [x.size, x instanceof Blob, x instanceof B].join(" ");
});
t("Response", R, () => {
  const x = new R("abc", { status: 201 });
  const w: any = new WeakSet();
  return [x.status, x instanceof Response, x instanceof R, w instanceof Response].join(" ");
});
t("EventTarget", ET, () => {
  const x = new ET();
  let n = 0;
  x.addEventListener("e", () => n++);
  x.dispatchEvent(new Event("e"));
  return [n, x instanceof EventTarget, x instanceof ET].join(" ");
});
t("URLSearchParams", USP, () => {
  const x = new USP("a=1&b=2&c=3");
  return [x.size, x.get("c"), x instanceof URLSearchParams, x instanceof USP].join(" ");
});
t("Map", M, () => {
  const x = new M([[1, 2]]);
  return [x.size, x.get(1), x instanceof Map, x instanceof M].join(" ");
});
t("Set", S, () => {
  const x = new S([1, 2, 2, 3]);
  return [x.size, x instanceof Set, x instanceof S].join(" ");
});
