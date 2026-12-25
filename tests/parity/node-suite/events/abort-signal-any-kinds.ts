// `AbortSignal.any` takes an iterable of AbortSignals; any other argument, and
// any other element, is a TypeError.
const live = new AbortController();
const other = new AbortController();

function* signals() {
  yield live.signal;
  yield other.signal;
}
const kinds: [string, any][] = [
  ["undefined", undefined], ["null", null], ["true", true], ["integer", 5],
  ["bigint", 5n], ["symbol", Symbol("s")],
  ["object", {}], ["array-like", { length: 1, 0: live.signal }], ["function", () => 1], ["date", new Date(0)],
  ["a signal", live.signal], ["null iterator", { [Symbol.iterator]: null }],
  ["empty array", []], ["array", [live.signal]], ["hole", [, live.signal]], ["mixed", [live.signal, 5]],
  ["fraction element", [0.1]], ["string element", ["a"]], ["object element", [{}]], ["null element", [null]],
  ["aborted first", [AbortSignal.abort("early"), 5]], ["aborted", [live.signal, AbortSignal.abort("reason")]],
  ["set", new Set([live.signal])], ["generator", signals()], ["map values", new Map([[1, live.signal]]).values()],
  ["proxy", new Proxy([live.signal], {})], ["string object", new String("ab")],
];
const any: any = AbortSignal.any;
for (const [name, value] of kinds) {
  for (const [form, make] of [
    ["direct", () => AbortSignal.any(value)],
    ["as a value", () => any.call(AbortSignal, name === "generator" ? signals() : value)],
  ] as [string, () => AbortSignal][]) {
    try {
      const made = make();
      console.log(name, form, "->", made instanceof AbortSignal, made.aborted, made.reason);
    } catch (e: any) {
      console.log(name, form, "->", e.name, e.code, e.message);
    }
  }
}

const followed = AbortSignal.any(signals());
followed.addEventListener("abort", () => console.log("followed", followed.reason));
other.abort("other");
console.log(followed.aborted, AbortSignal.any(new Set([live.signal])).aborted);
