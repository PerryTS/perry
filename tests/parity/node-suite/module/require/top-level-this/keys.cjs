this.name = "made";
class Keyed { [this.name]() { return this instanceof Keyed; } static [this.name + "Too"] = 2; }
exports.Keyed = Keyed;
exports.object = { get [this.name]() { return this === exports.object; } };
