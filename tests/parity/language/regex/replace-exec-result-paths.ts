// MEM2 R1: String.prototype.replace/replaceAll and RegExp.prototype[@@replace]
// over every path: direct (builtin, no names), general (named groups,
// user exec, non-number lastIndex), literal, Symbol.replace, proxies.
function show(label: string, value: unknown): void {
  console.log(label + ": " + JSON.stringify(value));
}

// String replacements: $1, $&, $<name>, $$, $`, $'
show("t1", "a-b-c".replace(/-(\w)/, "[$1|$&|$$|$`|$']"));
show("t2", "a-b-c".replace(/-(\w)/g, "[$1]"));
show("t3", "2026-12-02".replace(/(?<y>\d+)-(?<m>\d+)-(?<d>\d+)/, "$<d>.$<m>.$<y> ($1)"));
show("t4", "x1y2z3".replace(/(?<n>\d)/g, "<$<n>|$1|$&|$$>"));
show("t5", "x1y2z3".replaceAll(/(?<n>\d)/g, "#$<missing>#"));
show("t6", "aaa".replace(/(?<a>a)(?<b>b)?/g, "[$<a>$<b>$2]"));
show("t7", "abc".replace(/(x)?/g, "[$1]"));
show("t8", "abc".replace(/(?<x>x)?/g, "[$<x>]"));

// No match: direct, general (named groups), string search.
show("n1", "aaaa".replace(/ab/, "X"));
show("n2", "aaaa".replace(/(?<q>a)b/, "X"));
show("n3", "aaaa".replace(/(?<q>a)b/g, (m: string) => "F" + m));
show("n4", "aaaa".replace("ab", "X"));
show("n5", "aaaa".replaceAll("ab", () => "Y"));

// Empty matches.
show("e1", "abc".replace(/(?:)/g, "-"));
show("e2", "abc".replace(/(?<e>)/g, "<$<e>>"));
show("e3", "a\u{1F600}b".replace(/(?<e>)/gu, "|"));
show("e4", "a\u{1F600}b".replace(/(?<e>)/g, "|"));
show("e5", "abc".replace(/(?<e>)/g, (...a: unknown[]) => String(a.length)));

// Function replacers: the argument list, with and without named groups.
show("f1", "a-b-c".replace(/-/g, (m: string, i: number) => String(i)));
show("f2", "x1y22".replace(/(\d)(\d)?/g, (...args: unknown[]) => JSON.stringify(args)));
show("f3", "x1y22".replace(/(?<a>\d)(?<b>\d)?/g, (...args: unknown[]) => JSON.stringify(args)));
show("f4", "k=v;p=q".replace(/(?<key>\w)=(?<val>\w)/g, function (this: unknown, ...a: any[]) {
  const g = a[a.length - 1];
  return typeof this + ":" + g.val + "=" + g.key + ":" + Object.getPrototypeOf(g);
}));
show("f5", "aXbXc".replace("X", (...a: unknown[]) => JSON.stringify(a)));
show("f6", "aXbXc".replaceAll("X", (...a: unknown[]) => JSON.stringify(a)));
show("f7", "abc".replace(/b/, () => ({ toString() { return "T"; } }) as any));

// Flags: sticky, unicode, lastIndex.
const st = /(?<c>a)/y;
st.lastIndex = 1;
show("s1", ["baa".replace(st, "X"), st.lastIndex]);
show("s2", ["baa".replace(st, "X"), st.lastIndex]);
st.lastIndex = 0;
show("s3", ["baa".replace(st, "X"), st.lastIndex]);
const sg = /(?<c>a)/gy;
show("s4", ["aab".replace(sg, "X"), sg.lastIndex]);
const gl = /(?<c>a)/g;
gl.lastIndex = 5;
show("s5", ["banana".replace(gl, "o"), gl.lastIndex]);
const nl = /(?<c>a)/;
nl.lastIndex = 3;
show("s6", ["banana".replace(nl, "o"), nl.lastIndex]);
const ol = /(?<c>a)/;
(ol as any).lastIndex = { valueOf() { console.log("valueOf lastIndex"); return 0; } };
show("s7", "banana".replace(ol, "o"));
show("s8", "\u{1F600}\u{1F601}".replace(/(?<u>.)/gu, "[$<u>]"));
// A replacer that moves lastIndex: every match was collected before.
const mv = /(?<c>a)/g;
show("s9", "aaaa".replace(mv, (m: string) => { mv.lastIndex = 0; return "b"; }));

// Symbol.replace on a subclass, and a RegExp-like object.
class Sub extends RegExp {
  [Symbol.replace](s: string, r: any): string {
    return "sub(" + RegExp.prototype[Symbol.replace].call(this, s, r) + ")";
  }
}
show("y1", "a1b2".replace(new Sub("\\d", "g"), "#"));
show("y2", "a1b2".replace(new Sub("(?<d>\\d)", "g"), (m: string, ...r: unknown[]) => "<" + m + r.length + ">"));
class ExecSub extends RegExp {
  exec(s: string): RegExpExecArray | null {
    console.log("exec at " + this.lastIndex);
    return super.exec(s);
  }
}
show("y3", "a1b2".replace(new ExecSub("\\d", "g"), "#"));
const like = {
  [Symbol.replace](s: string, r: unknown) {
    return "like:" + s + ":" + typeof r;
  },
};
show("y4", "abc".replace(like as any, "z"));
show("y5", "abc".replaceAll(like as any, () => "z"));
let calls = 0;
const fake = {
  lastIndex: 0,
  flags: "g",
  global: true,
  unicode: false,
  exec(s: string) {
    calls++;
    if (calls > 2) return null;
    const r: any = { length: 3, 0: "b", 1: 7, 2: undefined, index: calls, groups: { n: "N" + calls } };
    return r;
  },
};
show("y6", RegExp.prototype[Symbol.replace].call(fake, "abcdef", "[$1|$2|$<n>|$&]"));
calls = 0;
show("y7", RegExp.prototype[Symbol.replace].call(fake, "abcdef", (...a: unknown[]) => JSON.stringify(a)));
// Exec result getters: the order of Gets.
const order = {
  lastIndex: 0,
  flags: "",
  exec() {
    const r: any = {};
    for (const k of ["length", "0", "index", "1", "groups"]) {
      Object.defineProperty(r, k, {
        get() {
          console.log("get " + k);
          return k === "length" ? 2 : k === "index" ? 1 : k === "groups" ? undefined : "v" + k;
        },
      });
    }
    return r;
  },
};
show("y8", RegExp.prototype[Symbol.replace].call(order, "xyz", (...a: unknown[]) => JSON.stringify(a)));
show("y9", RegExp.prototype[Symbol.replace].call(order, "xyz", "<$1>"));

// Proxy replacers: the apply trap sees the arguments as an array.
const trap = new Proxy(function (m: string) { return m.toUpperCase(); }, {
  apply(t, self, args) {
    console.log("trap " + Array.isArray(args) + " " + JSON.stringify(args));
    return Reflect.apply(t, self, args);
  },
});
show("p1", "a-b".replace(/-(\w)/g, trap as any));
show("p2", "a-b".replace(/-(?<w>\w)/g, trap as any));
show("p3", "a-b-c".replace("-", trap as any));
show("p4", "a-b-c".replaceAll("-", trap as any));
const ptarget = new Proxy({}, {
  get(t, k) {
    if (k === Symbol.replace) return (s: string, r: unknown) => "proxied:" + s;
    return undefined;
  },
});
show("p5", "q".replace(ptarget as any, "r"));

// Symbol.split and ToPrimitive of the search value share the call helper.
show("q1", "a,b".split({ [Symbol.split](s: string, l: unknown) { return [s, l]; } } as any, 3));
show("q2", "a-b".replace({ [Symbol.toPrimitive](h: string) { return h === "string" ? "-" : "?"; } } as any, "+"));
show("q3", "a-b".replace({ toString() { return "-"; }, valueOf() { return "b"; } } as any, "+"));

// Errors.
try { "a".replaceAll(/a/, "b"); } catch (e) { console.log("err1 " + (e as Error).constructor.name); }
try { "a".replace(/(?<x>a)/, () => { throw new Error("boom"); }); } catch (e) { console.log("err2 " + (e as Error).message); }
try { "a".replace({ [Symbol.replace]: 5 } as any, "b"); } catch (e) { console.log("err3 " + (e as Error).constructor.name); }
console.log("done");
