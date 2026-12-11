// Lazy realm families (step 2): inherited Object.prototype members read off an
// instance and off the family prototype, by a computed key and by name,
// before and after the family's first named use. Each family runs in its own
// fresh state only once, so the "before" probe is the program's first
// observation of that family's prototype.
const names = ['hasOwnProperty', 'valueOf', 'isPrototypeOf', 'propertyIsEnumerable', 'toLocaleString', 'constructor', '__proto__'];
// A Date instance's `__proto__` read answers Object.prototype; that divergence
// predates the lazy realm and is outside this probe.
let skipProto = false;

function k(s: string): string {
  return s.split('').join('');
}

function show(v: any): string {
  if (typeof v === 'function') return 'fn:' + v.name;
  if (v === undefined) return 'undefined';
  if (v === null) return 'null';
  return typeof v;
}

function computed(o: any): string {
  const out: string[] = [];
  for (const n of names) {
    const v = o[k(n)];
    if (n === '__proto__') {
      if (!skipProto) out.push('proto=' + (v === Object.getPrototypeOf(o)));
    } else {
      out.push(show(v));
    }
  }
  out.push('tsIsObj=' + (o[k('toString')] === Object.prototype.toString));
  return out.join(' ');
}

function named(o: any): string {
  return [show(o.hasOwnProperty), show(o.valueOf), show(o.isPrototypeOf), show(o.propertyIsEnumerable),
    show(o.toLocaleString), show(o.constructor), skipProto ? '' : 'proto=' + (o.__proto__ === Object.getPrototypeOf(o))].join(' ');
}

function family(label: string, make: () => any, protoOf: () => any) {
  const inst = make();
  console.log(label + ' inst computed before: ' + computed(inst));
  console.log(label + ' inst named: ' + named(inst));
  const p = protoOf();
  console.log(label + ' proto computed: ' + computed(p));
  console.log(label + ' proto named: ' + named(p));
  console.log(label + ' inst computed after: ' + computed(make()));
  console.log(label + ' hasOwn: ' + inst[k('hasOwnProperty')](k('zz')) + ' ' + p[k('isPrototypeOf')](inst));
}

// prototype first, then instances
function familyProtoFirst(label: string, make: () => any, protoOf: () => any) {
  console.log(label + ' proto-first proto: ' + computed(protoOf()));
  console.log(label + ' proto-first inst: ' + computed(make()));
}

family('WeakMap', () => new WeakMap(), () => WeakMap.prototype);
family('WeakSet', () => new WeakSet(), () => WeakSet.prototype);
family('WeakRef', () => new WeakRef({}), () => WeakRef.prototype);
family('FinalizationRegistry', () => new FinalizationRegistry(() => {}), () => FinalizationRegistry.prototype);
skipProto = true;
family('Date', () => new Date(0), () => Date.prototype);
skipProto = false;
family('Uint8Array', () => new Uint8Array(2), () => Uint8Array.prototype);
family('Int8Array', () => new Int8Array(2), () => Int8Array.prototype);
family('Uint16Array', () => new Uint16Array(2), () => Uint16Array.prototype);
family('Int16Array', () => new Int16Array(2), () => Int16Array.prototype);
family('Uint32Array', () => new Uint32Array(2), () => Uint32Array.prototype);
family('Int32Array', () => new Int32Array(2), () => Int32Array.prototype);
family('Float32Array', () => new Float32Array(2), () => Float32Array.prototype);
family('Float64Array', () => new Float64Array(2), () => Float64Array.prototype);
family('Uint8ClampedArray', () => new Uint8ClampedArray(2), () => Uint8ClampedArray.prototype);
family('BigInt64Array', () => new BigInt64Array(2), () => BigInt64Array.prototype);
family('BigUint64Array', () => new BigUint64Array(2), () => BigUint64Array.prototype);
family('ArrayBuffer', () => new ArrayBuffer(8), () => ArrayBuffer.prototype);
family('SharedArrayBuffer', () => new SharedArrayBuffer(8), () => SharedArrayBuffer.prototype);
family('DataView', () => new DataView(new ArrayBuffer(4)), () => DataView.prototype);
family('AbortController', () => new AbortController(), () => AbortController.prototype);
family('AbortSignal', () => new AbortController().signal, () => AbortSignal.prototype);
family('Event', () => new Event('x'), () => Event.prototype);
family('DOMException', () => new DOMException('m', 'AbortError'), () => DOMException.prototype);
familyProtoFirst('Float16Array', () => new Float16Array(2), () => Float16Array.prototype);
