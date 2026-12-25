// An own hasOwnProperty key on one receiver of the family: store, defineProperty, assign, computed store.
function mk(i) { return { a: i }; }
const xs = [mk(1), mk(2), mk(3), mk(4), mk(5)];
xs[1].hasOwnProperty = function (k) { return "own-store:" + k; };
Object.defineProperty(xs[2], "hasOwnProperty", { value: (k) => "own-define:" + k });
Object.assign(xs[3], { hasOwnProperty: (k) => "own-assign:" + k });
const name = ["has", "Own", "Property"].join("");
xs[4][name] = (k) => "own-computed:" + k;
for (const o of xs) console.log(String(o.hasOwnProperty("a")));
function mk2() { return { b: 1 }; }
const ys = [mk2(), mk2()];
ys[0].hasOwnProperty = null;
for (const o of ys) { try { console.log(o.hasOwnProperty("b")); } catch (e) { console.log(e instanceof TypeError ? "TE" : "other"); } }
