// Regression tests for #6699 (pi TUI wall #13 / gate 3): a class method invoked through a `Proxy`
// must run with `this === proxy`, so the method body's `this.field` reads/writes route back through
// the proxy's traps — exactly as node does.
class Theme {
  fgColors;
  constructor(entries: [string, string][]) {
    this.fgColors = new Map(entries);
  }
  fg(name: string): string {
    const ansi = this.fgColors.get(name);
    if (!ansi) throw new Error("unknown color: " + name);
    return "<" + ansi + ">";
  }
  whoami(): unknown {
    return this;
  }
}
const KEY = Symbol.for("pi:theme");
(globalThis as any)[KEY] = new Theme([["red", "31"], ["green", "32"]]);
const theme: any = new Proxy({}, {
  get(_t, prop) {
    const t = (globalThis as any)[KEY];
    if (!t) throw new Error("Theme not initialized. Call initTheme() first.");
    return t[prop];
  },
});
console.log("fg red:", theme.fg("red"));
console.log("fg green:", theme.fg("green"));
console.log("this===proxy:", theme.whoami() === theme);
console.log("typeof this:", typeof theme.whoami());
