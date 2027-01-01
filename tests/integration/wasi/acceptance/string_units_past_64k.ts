// A loop over the units of a string that is not ASCII, past byte 65,535: the
// place of the next character must keep all its bits in a 32-bit address space.
function hash(text: any): number {
  let h = 7;
  for (let i = 0; i < text.length; i++) h = (h * 31 + text.charCodeAt(i)) & 0xffffff;
  return h;
}
function lastUnits(text: any, from: any): number {
  let h = 0;
  for (let i = from; i < text.length; i++) h = (h * 7 + text.charCodeAt(i)) & 0xffffff;
  return h;
}
const text = "a".repeat(70000) + "\u{1f600}bcd\u00e9";
console.log(text.length, hash(text), lastUnits(text, 69999), lastUnits(text, 70001));
const wide = "\u6f22\u{1f600}".repeat(12000);
console.log(wide.length, hash(wide), lastUnits(wide, 35990), lastUnits(wide, 35999));
