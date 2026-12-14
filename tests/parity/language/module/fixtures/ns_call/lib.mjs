export function count() { return arguments.length }
export { count as renamed };
export function who() { return this }
export function whoArgs(a) { return [this, a, arguments.length] }
export function third(a, b) { return [a, b, arguments[2], arguments.length] }
export function rest(a, ...r) { return [a, r.length, r.join("|")] }
export function defs(a = 1, b = a + 1) { return [a, b, arguments.length] }
export function restOnly(...r) { return r.length }
export function leak() { return Array.from(arguments).join(",") }
export const fexpr = function (a) { return [this && this.tag, a, arguments.length, arguments[1]] };
export const fexprThis = function () { return this };
export const arrow = (a, b = 5, ...r) => [a, b, r.length, r[0]];
export const arrow0 = (a) => a;
export async function asy(a) { return [a, arguments.length, arguments[1], this !== undefined] }
export function* gen(a) { yield a; yield arguments.length; yield arguments[1]; yield this !== undefined }
export class K { constructor(a) { this.a = a; this.n = arguments.length } static s() { return [this === K, arguments.length] } }
export default function (a) { return ["def", a, arguments.length, arguments[1]] }
export let mut = function () { return ["m1", arguments.length] };
export function setMut() { mut = function () { return ["m2", arguments.length, this === undefined] } }
export function getNew() { return new.target === undefined }
export function plain(a, b) { return a + b }
export function thisNum() { return typeof this === "object" ? Object.keys(this).length : -1 }
