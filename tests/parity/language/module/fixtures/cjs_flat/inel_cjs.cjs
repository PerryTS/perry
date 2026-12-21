// A body binding named like the wrapper's own module-scope `_cjs`.
const _cjs = 'mine';
class C { v() { return _cjs; } }
exports.v = new C().v();
