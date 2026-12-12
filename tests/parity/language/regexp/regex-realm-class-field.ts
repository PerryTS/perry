// A regex in a class field and a static field, before any other builtin use.
class Lexer {
  static ident = /^[A-Za-z_]\w*/;
  num = /^\d+/y;
  scan(s: string): string[] {
    const out: string[] = [];
    let i = 0;
    while (i < s.length) {
      const rest = s.slice(i);
      const m = Lexer.ident.exec(rest) || this.num.exec(rest);
      this.num.lastIndex = 0;
      if (m) { out.push(m[0]); i += m[0].length; } else { i++; }
    }
    return out;
  }
}
const lx = new Lexer();
const toks = lx.scan("foo 12 bar_3 45x");
const other = new Lexer();
console.log(toks.join("|"));
console.log(lx.num === other.num, lx.num.source === other.num.source, Lexer.ident.flags, lx.num.sticky);
console.log(lx.num instanceof RegExp, Object.getPrototypeOf(Lexer.ident) === RegExp.prototype);
