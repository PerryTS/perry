const B = function Fake() {}.bind(null);
const P = new Proxy(B, {});
function t(name, f) {
  try { f(); console.log(name, "no throw"); }
  catch (e) { console.log(name, e.constructor.name); }
}
t("bound-in-fn", () => { class S extends B {} });
t("proxy-in-fn", () => { class S extends P {} });
t("expr-proxy", () => { const S = class extends P {}; });
try { class S extends P {} console.log("top proxy no throw"); }
catch (e) { console.log("top proxy", e.constructor.name); }

function check(parent) {
  class D extends parent {}
  console.log(Object.getPrototypeOf(D.prototype) === null);
}
function expression(parent) {
  const E = class extends parent {};
  console.log(Object.getPrototypeOf(E.prototype) === null);
}
function F() {}
F.prototype = 1;
t("number", () => check(F));
t("expr-number", () => expression(F));
F.prototype = null;
t("null", () => check(F));
t("expr-null", () => expression(F));

function trapped(value) {
  return new Proxy(B, {
    get(target, key) {
      if (key === "prototype") {
        console.log("get", value);
        return value;
      }
      return target[key];
    }
  });
}
t("trap-number", () => check(trapped(1)));
t("trap-undefined", () => expression(trapped(undefined)));
t("trap-null", () => check(trapped(null)));
t("expr-trap-null", () => expression(trapped(null)));

// A throwing first definition must not skip the read on a later evaluation.
function repeated(parent) { class R extends parent {} }
t("first-trap", () => repeated(trapped(1)));
t("second-trap", () => repeated(trapped(null)));
