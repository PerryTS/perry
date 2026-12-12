// Heritage expressions that are not a bare global name keep the ordinary read.
const pick = process.argv.length > 100;
class Comma extends (0, Error) {}
class Choice extends (pick ? Set : Map)<string, number> {}
const Alias = RangeError;
class ViaAlias extends Alias {}
function make() {
  class Local extends Error {}
  return Local;
}
const L1 = make();
const L2 = make();

console.log(new Comma("c") instanceof Error, Object.getPrototypeOf(Comma) === Error);
const ch = new Choice();
ch.set("k", 1);
console.log(ch instanceof Map, ch.get("k"));
console.log(new ViaAlias("v") instanceof RangeError, Object.getPrototypeOf(ViaAlias) === RangeError);
console.log(L1 !== L2, new L1("l") instanceof Error, new L2("l") instanceof L2, new L1("l") instanceof L2);
