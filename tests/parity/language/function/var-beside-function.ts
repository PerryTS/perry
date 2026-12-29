// @ts-nocheck
// `var P = function ...` beside `function P` in one function body: only the
// declaration runs at entry, the initializer runs in place.
function reads() {
  console.log(P());
  function P() { return 1; }
  const old = P;
  console.log(P());
  var P = function () { return 2; };
  console.log(P(), old(), old === P);
}
reads();

function wraps() {
  function debounce(x) { return x; }
  debounce.count = 1;
  var orig = debounce;
  var debounce = function (x) { return orig(x) + 1; };
  return [debounce(1), orig.count, debounce.count].join();
}
console.log(wraps());

function early(c) {
  function P() { return 1; }
  if (!c) return P();
  var P = function () { return 2; };
  return P();
}
console.log(early(1), early(0));

function arrows() {
  function P() { return 1; }
  var old = P, P = () => 2;
  return [old(), P()].join();
}
console.log(arrows());

function captured() {
  const seen = () => P();
  const first = seen();
  function P() { return 1; }
  var P = function () { return 2; };
  return [first, seen()].join();
}
console.log(captured());

function twice() {
  const old = P();
  function P() { return 1; }
  function P() { return 2; }
  var P = function () { return 3; };
  return [old, P()].join();
}
console.log(twice());

function generators() {
  const old = P;
  function* P() { yield 1; }
  var P = function* () { yield 2; };
  return [...old(), ...P()].join();
}
console.log(generators());

function prototypes() {
  function P() { this.a = 1; }
  const old = P;
  var P = function () { this.a = 2; };
  P.prototype.go = function () { return "two"; };
  return [typeof new old().go, typeof new P().go, new old().a, new P().a].join();
}
console.log(prototypes());

const arrow = () => {
  function P() { return 1; }
  var old = P;
  var P = function () { return old() + 1; };
  return P();
};
class C {
  m() {
    function P() { return 1; }
    var old = P;
    var P = () => 2;
    return old() + P();
  }
}
console.log(arrow(), new C().m());

async function asyncBody() {
  async function P() { return 1; }
  var old = P;
  var P = async () => 2;
  return [await old(), await P()].join();
}
asyncBody().then((v) => console.log(v));

function bothAtEntry() {
  const seen = [typeof P, P()];
  const old = P;
  function P() { return 1; }
  function P() { return 2; }
  var P = function () { return 3; };
  return [...seen, old(), P(), old === P].join();
}
console.log(bothAtEntry());

// A call before the declaration: every form is bound at entry, with and without
// a `var` of the same name after it.
function calledPlain() {
  const early = P();
  function P() { return 1; }
  return early;
}
function calledPlainVar() {
  const early = P();
  function P() { return 1; }
  var P = function () { return 2; };
  return [early, P()].join();
}
console.log(calledPlain(), calledPlainVar());

function calledAsync() {
  const early = P();
  async function P() { return 1; }
  return early;
}
async function calledAsyncVar() {
  const early = P();
  async function P() { return 1; }
  var P = async function () { return 2; };
  return [await early, await P()].join();
}

function calledGenerator() {
  const early = P();
  function* P() { yield 1; }
  return [...early].join();
}
function calledGeneratorVar() {
  const early = P();
  function* P() { yield 1; }
  var P = function* () { yield 2; };
  return [...early, ...P()].join();
}
console.log(calledGenerator(), calledGeneratorVar());

async function drain(it) {
  const out = [];
  for await (const v of it) out.push(v);
  return out;
}
function calledAsyncGenerator() {
  const early = P();
  async function* P() { yield 1; }
  return drain(early);
}
async function calledAsyncGeneratorVar() {
  const early = P();
  async function* P() { yield 1; }
  var P = async function* () { yield 2; };
  return [...(await drain(early)), ...(await drain(P()))].join();
}

function calledTwice() {
  const early = P();
  function P() { return 1; }
  function P() { return 2; }
  return early;
}
function calledTwiceVar() {
  const early = P();
  function P() { return 1; }
  function P() { return 2; }
  var P = function () { return 3; };
  return [early, P()].join();
}
console.log(calledTwice(), calledTwiceVar());

const calledInArrow = () => {
  const early = P();
  function P() { return 1; }
  return early;
};
const calledInArrowVar = () => {
  const early = P();
  function P() { return 1; }
  var P = function () { return 2; };
  return [early, P()].join();
};
class D {
  plain() {
    const early = P();
    function P() { return 1; }
    return early;
  }
  withVar() {
    const early = P();
    function P() { return 1; }
    var P = function () { return 2; };
    return [early, P()].join();
  }
}
console.log(calledInArrow(), calledInArrowVar(), new D().plain(), new D().withVar());

(async () => {
  console.log(await calledAsync(), await calledAsyncVar());
  console.log((await calledAsyncGenerator()).join(), await calledAsyncGeneratorVar());
})();
