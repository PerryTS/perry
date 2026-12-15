// A class declared before the const its static initializer reads: defining
// the class throws, as in Node.
class Early { static V = LATE; }
const LATE = 5;
exports.V = Early.V;
