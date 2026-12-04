// A constructor whose prototype is a RegExp gives its subclass instances the protocol methods.
function Base() {}
Base.prototype = /a/;
class Pattern extends (Base as any) {
  source = "\\p{L}";
  flags = "u";
}
console.log(JSON.stringify("aéb1".split(new Pattern() as any)));
