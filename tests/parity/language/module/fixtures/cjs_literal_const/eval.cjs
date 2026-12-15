const E = 3;
class EvalReader { read() { return E; } }
exports.read = () => new EvalReader().read();
exports.viaEval = eval('E + 1');
