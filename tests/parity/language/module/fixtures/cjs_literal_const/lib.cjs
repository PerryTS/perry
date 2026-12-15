const INITIAL_SIZE = 10;
const NAME = 'it\'s "q"\n';
const NOTHING = null;
const MISSING = undefined;
const ON = true;
const CAPACITY = (32 * 1024);
const STEP = INITIAL_SIZE * 2 - 1;
const HALF = -INITIAL_SIZE / 4;
const K = 7;

class Vector {
  static LIMIT = CAPACITY + 1;
  constructor(size = INITIAL_SIZE) {
    this.size = size;
    this.name = NAME;
    this.nothing = NOTHING;
    this.missing = MISSING;
    this.on = ON;
    this.cap = CAPACITY;
  }
  grow(by = STEP) { return this.size + by + HALF; }
  label() { return describe(this.size); }
  shadowed() { const K = 'inner'; return K; }
  kinds() {
    return [typeof NOTHING, typeof MISSING, NOTHING === undefined, NOTHING == undefined,
      MISSING === undefined, typeof ON, typeof NAME].join('/');
  }
}

function describe(n) { return NAME.trim() + ':' + n + ':' + K; }

exports.Vector = Vector;
exports.K = K;
exports.NAME = NAME;
exports.NOTHING = NOTHING;
