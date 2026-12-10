const tag = (v) => Object.prototype.toString.call(v);
export function Union(...m) { return m.join("+") }
export function both(a, ...r) { return [a, r.length, arguments.length, arguments[0], tag(arguments), tag(r), this === undefined ? "u" : typeof this] }
export function all() { return [tag(arguments), arguments.length, [...arguments].join()] }
export function allThis() { return [Array.from(arguments).join(), this?.marker] }
export function cntThis(a) { return [arguments.length, this?.marker] }
export function cntThis0() { return arguments.length + (this ? 100 : 0) }
export const marker = "eff";
export const succeed = (v) => ["s", v];
export const viaApply = function () { return Union.apply(this, arguments) + (this?.marker ?? "-") };
const dual = (n, body) => function () { return arguments.length >= n ? body.apply(this, arguments) : (self) => body(self, ...arguments) };
export const map = dual(2, function (s, f) { return [f(s), this?.marker] });
export const alias = cntThis;
export { cntThis as cntAlias, allThis as "str name" };
export class Box { constructor(v) { this.v = v; this.n = arguments.length } static of(v) { return [new this(v, 1), this === Box, arguments.length] } }
export function boom(a) { if (this?.marker === "eff" && arguments.length === 2) throw new Error("boom " + a); return "no" }
export async function aThis(a, b) { await null; return [this?.marker, a, b, arguments.length] }
export function* gThis(a) { yield this?.marker; yield arguments.length; yield a }
export async function* agThis(a) { yield this?.marker; await null; yield arguments.length }
export function newT() { return new.target === undefined ? this?.marker : "new" }
export function keys() { return Object.keys(this).length > 5 && "succeed" in this && this.succeed(3)[1] }
export function six(a, b, c, d, e, f, g) { return [a, g, arguments.length, this.marker] }
export function callee() { try { return arguments.callee } catch (e) { return e.constructor.name } }
export function arrowIn(a) { return [1].map(() => [this?.marker, arguments.length, a])[0] }
export function gc(o, n) { const keep = []; for (let i = 0; i < n; i++) keep.push({ i, s: "x" + i }); return [o.k, keep.length, this.marker, arguments[0].k, arguments[2].k] }
export default function () { return [this?.marker, arguments.length] }
