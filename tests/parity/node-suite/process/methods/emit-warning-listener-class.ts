// A program Error class as the warning: its declared fields hold what the
// `warning` listener wrote.
class Deprecation extends Error {
  hits: any = 0;
  phase: "new" | "reported" = "new";
  constructor(message: string) {
    super(message);
    this.name = "Deprecation";
  }
}

const direct = new Deprecation("direct");
const aliased = new Deprecation("aliased");

function report(d: Deprecation) {
  console.log(d.message, d.hits + 1, typeof d.hits, d.phase === "new" ? "new" : "reported");
}

process.on("warning", (e: any) => {
  console.log("listener", e === direct || e === aliased, e instanceof Deprecation, e.name);
  e.hits = "many";
  e.phase = "reported";
});

process.emitWarning(direct);
const warn = process.emitWarning;
warn(aliased);
report(direct);
report(aliased);
setTimeout(() => {
  report(direct);
  report(aliased);
}, 20);
