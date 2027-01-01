// Which clause bodies hand control to the next clause (ECMA-262 14.12.2):
// only those that complete normally. Every result is read through a field.
class A { p = 1; name = "A"; }
class B { p = 2; name = "B"; }
class C { p = "three"; name = "C"; }
const a = new A(), b = new B(), c = new C();
const n = process.argv.length; // at least 2, not known to the compiler
const log: string[] = [];
function show(what: string, v: any) { console.log(what, v === undefined ? "undefined" : v.name + ":" + v.p); }

// Braces around a return.
function braces(k: string): any {
  switch (k) {
    case "a": { return a; }
    case "b": { { return b; } }
    default: { return c; }
  }
}
show("braces a", braces("a")); show("braces b", braces("b")); show("braces z", braces("z"));

// A real fall-through: the block may complete.
function falls(k: string, q: number): any {
  let r: any = a;
  switch (k) {
    case "a": { if (q > 90) return a; }
    case "b": { r = b; for (;;) { break; } }
    case "c": r = c.p === "three" && k === "c" ? c : r; break;
    default: { r = undefined; }
  }
  return r;
}
show("falls a", falls("a", n)); show("falls a 91", falls("a", 91)); show("falls b", falls("b", n));
show("falls c", falls("c", n)); show("falls z", falls("z", n));

// A labeled break that leaves a block in the clause, or the switch.
function labels(k: string, q: number): any {
  let r: any = a;
  out: {
    switch (k) {
      case "a": inner: { if (q > 0) break inner; return a; }
      case "b": { r = b; break out; }
      case "c": { r = c; break; }
      default: return undefined;
    }
    log.push("after switch " + k);
  }
  return r;
}
show("labels a", labels("a", n)); show("labels a -1", labels("a", -1)); show("labels b", labels("b", n));
show("labels c", labels("c", n)); show("labels z", labels("z", n));

// break and continue that belong to a loop or switch in the clause, or to
// one around it.
function nested(k: string, q: number): any {
  let r: any = undefined;
  for (let i = 0; i < 3; i++) {
    switch (k) {
      case "a": { for (let j = 0; j < 2; j++) { if (j === 1) break; } }
      case "b": { switch (q) { case -5: break; default: { r = b; break; } } }
      case "c": { log.push(k + i); if (i === 0) { continue; } else { r = r === undefined ? c : r; break; } }
      case "d": { r = a; continue; }
      default: return a;
    }
    log.push("end " + k + i);
  }
  return r;
}
for (const k of ["a", "b", "c", "d", "z"]) show("nested " + k, nested(k, n));

// try / catch / finally.
function tries(k: string, q: number): any {
  let r: any = undefined;
  switch (k) {
    case "a": { try { return a; } finally { log.push("fin a"); } }
    case "b": { try { if (q > 0) throw b; return a; } catch (e: any) { r = e; } }
    case "c": { try { r = r === undefined ? c : r; } finally { if (q > 90) return a; } }
    case "d": { log.push("d after " + k); break; }
    case "e": { x: try { return a; } finally { break x; } }
    case "f": { try { throw a; } catch (e) { return e; } finally { log.push("fin f " + k); } }
    case "g": { try { return a; } finally { return b; } }
    default: { throw c; }
  }
  return r;
}
for (const k of ["a", "b", "c", "d", "e", "f", "g"]) show("tries " + k, tries(k, n));
show("tries c 91", tries("c", 91));
try { tries("z", n); } catch (e) { show("thrown", e); }

// default first and in the middle; empty groups.
function middle(k: string, q: number): any {
  switch (k) {
    case "a": { return a; }
    default: { if (q > 90) { return undefined; } }
    case "b":
    case "c": { return k === "a" ? undefined : b; }
    case "d": { throw c; }
    case "e":
  }
  return c;
}
for (const k of ["a", "b", "c", "e", "z"]) show("middle " + k, middle(k, n));
show("middle z 91", middle("z", 91));
try { middle("d", n); } catch (e) { show("thrown", e); }
function first(k: any): any {
  switch (k) { default: { log.push("default " + k); } case "a": { return a; } case "b": { return b; } }
}
for (const k of ["a", "b", "z", 1, null]) show("first " + k, first(k));

// if / else as the end of a clause.
function arms(k: string, q: number): any {
  switch (k) {
    case "a": { if (q > 90) { return a; } else { throw b; } }
    case "b": if (q > 90) { return b; } else if (q > 80) { throw a; }
    default: { return c; }
  }
}
show("arms a", arms("a", 91)); show("arms b", arms("b", n)); show("arms b 91", arms("b", 91));
for (const [k, q] of [["a", n], ["b", 85]] as any) try { arms(k, q); } catch (e) { show("arms threw", e); }
console.log(log.join("|"));
