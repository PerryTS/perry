// A store into a typed array under a key that is an element read: past the end of
// the key array the key is `undefined`, the property "undefined", which gets the
// value itself and not its element conversion.
type Any = any;
const own = (a: Any): string => Object.keys(a).filter((k) => !/^\d+$/.test(k)).map((k) => `${k}=${String(a[k])}`).join() || "-";
const row = (name: string, a: Any, value: unknown): void => { console.log(name, Array.from(a).join(), own(a), String(value)); };
const keys = new Uint8Array([3, 1, 2, 9]);
const values = new Uint32Array([10, 200, 4294967295, 70000]);

function setInt8Array(a: Int8Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] + 1; }
function setInt8ArrayValue(a: Int8Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] + 1); }
function orInt8Array(a: Int8Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] | 0; }
function orInt8ArrayValue(a: Int8Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] | 0); }
function mulInt8Array(a: Int8Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] * 3; }
function mulInt8ArrayValue(a: Int8Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] * 3); }
function plainInt8Array(a: Int8Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i]; }
function plainInt8ArrayValue(a: Int8Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i]); }
function bigInt8Array(a: Int8Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] * val[i + 1] * 7; }
function bigInt8ArrayValue(a: Int8Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] * val[i + 1] * 7); }
function addInt8Array(a: Int8Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] += val[i] + 1; }
function addInt8ArrayValue(a: Int8Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] += val[i] + 1); }
function incInt8Array(a: Int8Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]]++; }
function incInt8ArrayValue(a: Int8Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]]++); }
function decInt8Array(a: Int8Array, key: Uint8Array, val: Uint32Array, i: number): void { --a[key[i]]; }
function decInt8ArrayValue(a: Int8Array, key: Uint8Array, val: Uint32Array, i: number): number { return (--a[key[i]]); }
function sumInt8Array(a: Int8Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i] + 1] = val[i] + 1; }
function sumInt8ArrayValue(a: Int8Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i] + 1] = val[i] + 1); }
function conditionalInt8Array(a: Int8Array, key: Uint8Array, val: Uint32Array, i: number): void { a[i < 9 ? key[i] : 0] = val[i] + 2; }
function conditionalInt8ArrayValue(a: Int8Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[i < 9 ? key[i] : 0] = val[i] + 2); }
function setUint8Array(a: Uint8Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] + 1; }
function setUint8ArrayValue(a: Uint8Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] + 1); }
function orUint8Array(a: Uint8Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] | 0; }
function orUint8ArrayValue(a: Uint8Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] | 0); }
function mulUint8Array(a: Uint8Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] * 3; }
function mulUint8ArrayValue(a: Uint8Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] * 3); }
function plainUint8Array(a: Uint8Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i]; }
function plainUint8ArrayValue(a: Uint8Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i]); }
function bigUint8Array(a: Uint8Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] * val[i + 1] * 7; }
function bigUint8ArrayValue(a: Uint8Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] * val[i + 1] * 7); }
function addUint8Array(a: Uint8Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] += val[i] + 1; }
function addUint8ArrayValue(a: Uint8Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] += val[i] + 1); }
function incUint8Array(a: Uint8Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]]++; }
function incUint8ArrayValue(a: Uint8Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]]++); }
function decUint8Array(a: Uint8Array, key: Uint8Array, val: Uint32Array, i: number): void { --a[key[i]]; }
function decUint8ArrayValue(a: Uint8Array, key: Uint8Array, val: Uint32Array, i: number): number { return (--a[key[i]]); }
function sumUint8Array(a: Uint8Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i] + 1] = val[i] + 1; }
function sumUint8ArrayValue(a: Uint8Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i] + 1] = val[i] + 1); }
function conditionalUint8Array(a: Uint8Array, key: Uint8Array, val: Uint32Array, i: number): void { a[i < 9 ? key[i] : 0] = val[i] + 2; }
function conditionalUint8ArrayValue(a: Uint8Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[i < 9 ? key[i] : 0] = val[i] + 2); }
function setUint8ClampedArray(a: Uint8ClampedArray, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] + 1; }
function setUint8ClampedArrayValue(a: Uint8ClampedArray, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] + 1); }
function orUint8ClampedArray(a: Uint8ClampedArray, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] | 0; }
function orUint8ClampedArrayValue(a: Uint8ClampedArray, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] | 0); }
function mulUint8ClampedArray(a: Uint8ClampedArray, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] * 3; }
function mulUint8ClampedArrayValue(a: Uint8ClampedArray, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] * 3); }
function plainUint8ClampedArray(a: Uint8ClampedArray, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i]; }
function plainUint8ClampedArrayValue(a: Uint8ClampedArray, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i]); }
function bigUint8ClampedArray(a: Uint8ClampedArray, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] * val[i + 1] * 7; }
function bigUint8ClampedArrayValue(a: Uint8ClampedArray, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] * val[i + 1] * 7); }
function addUint8ClampedArray(a: Uint8ClampedArray, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] += val[i] + 1; }
function addUint8ClampedArrayValue(a: Uint8ClampedArray, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] += val[i] + 1); }
function incUint8ClampedArray(a: Uint8ClampedArray, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]]++; }
function incUint8ClampedArrayValue(a: Uint8ClampedArray, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]]++); }
function decUint8ClampedArray(a: Uint8ClampedArray, key: Uint8Array, val: Uint32Array, i: number): void { --a[key[i]]; }
function decUint8ClampedArrayValue(a: Uint8ClampedArray, key: Uint8Array, val: Uint32Array, i: number): number { return (--a[key[i]]); }
function sumUint8ClampedArray(a: Uint8ClampedArray, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i] + 1] = val[i] + 1; }
function sumUint8ClampedArrayValue(a: Uint8ClampedArray, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i] + 1] = val[i] + 1); }
function conditionalUint8ClampedArray(a: Uint8ClampedArray, key: Uint8Array, val: Uint32Array, i: number): void { a[i < 9 ? key[i] : 0] = val[i] + 2; }
function conditionalUint8ClampedArrayValue(a: Uint8ClampedArray, key: Uint8Array, val: Uint32Array, i: number): number { return (a[i < 9 ? key[i] : 0] = val[i] + 2); }
function setInt16Array(a: Int16Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] + 1; }
function setInt16ArrayValue(a: Int16Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] + 1); }
function orInt16Array(a: Int16Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] | 0; }
function orInt16ArrayValue(a: Int16Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] | 0); }
function mulInt16Array(a: Int16Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] * 3; }
function mulInt16ArrayValue(a: Int16Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] * 3); }
function plainInt16Array(a: Int16Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i]; }
function plainInt16ArrayValue(a: Int16Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i]); }
function bigInt16Array(a: Int16Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] * val[i + 1] * 7; }
function bigInt16ArrayValue(a: Int16Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] * val[i + 1] * 7); }
function addInt16Array(a: Int16Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] += val[i] + 1; }
function addInt16ArrayValue(a: Int16Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] += val[i] + 1); }
function incInt16Array(a: Int16Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]]++; }
function incInt16ArrayValue(a: Int16Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]]++); }
function decInt16Array(a: Int16Array, key: Uint8Array, val: Uint32Array, i: number): void { --a[key[i]]; }
function decInt16ArrayValue(a: Int16Array, key: Uint8Array, val: Uint32Array, i: number): number { return (--a[key[i]]); }
function sumInt16Array(a: Int16Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i] + 1] = val[i] + 1; }
function sumInt16ArrayValue(a: Int16Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i] + 1] = val[i] + 1); }
function conditionalInt16Array(a: Int16Array, key: Uint8Array, val: Uint32Array, i: number): void { a[i < 9 ? key[i] : 0] = val[i] + 2; }
function conditionalInt16ArrayValue(a: Int16Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[i < 9 ? key[i] : 0] = val[i] + 2); }
function setUint16Array(a: Uint16Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] + 1; }
function setUint16ArrayValue(a: Uint16Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] + 1); }
function orUint16Array(a: Uint16Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] | 0; }
function orUint16ArrayValue(a: Uint16Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] | 0); }
function mulUint16Array(a: Uint16Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] * 3; }
function mulUint16ArrayValue(a: Uint16Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] * 3); }
function plainUint16Array(a: Uint16Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i]; }
function plainUint16ArrayValue(a: Uint16Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i]); }
function bigUint16Array(a: Uint16Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] * val[i + 1] * 7; }
function bigUint16ArrayValue(a: Uint16Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] * val[i + 1] * 7); }
function addUint16Array(a: Uint16Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] += val[i] + 1; }
function addUint16ArrayValue(a: Uint16Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] += val[i] + 1); }
function incUint16Array(a: Uint16Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]]++; }
function incUint16ArrayValue(a: Uint16Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]]++); }
function decUint16Array(a: Uint16Array, key: Uint8Array, val: Uint32Array, i: number): void { --a[key[i]]; }
function decUint16ArrayValue(a: Uint16Array, key: Uint8Array, val: Uint32Array, i: number): number { return (--a[key[i]]); }
function sumUint16Array(a: Uint16Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i] + 1] = val[i] + 1; }
function sumUint16ArrayValue(a: Uint16Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i] + 1] = val[i] + 1); }
function conditionalUint16Array(a: Uint16Array, key: Uint8Array, val: Uint32Array, i: number): void { a[i < 9 ? key[i] : 0] = val[i] + 2; }
function conditionalUint16ArrayValue(a: Uint16Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[i < 9 ? key[i] : 0] = val[i] + 2); }
function setInt32Array(a: Int32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] + 1; }
function setInt32ArrayValue(a: Int32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] + 1); }
function orInt32Array(a: Int32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] | 0; }
function orInt32ArrayValue(a: Int32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] | 0); }
function mulInt32Array(a: Int32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] * 3; }
function mulInt32ArrayValue(a: Int32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] * 3); }
function plainInt32Array(a: Int32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i]; }
function plainInt32ArrayValue(a: Int32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i]); }
function bigInt32Array(a: Int32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] * val[i + 1] * 7; }
function bigInt32ArrayValue(a: Int32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] * val[i + 1] * 7); }
function addInt32Array(a: Int32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] += val[i] + 1; }
function addInt32ArrayValue(a: Int32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] += val[i] + 1); }
function incInt32Array(a: Int32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]]++; }
function incInt32ArrayValue(a: Int32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]]++); }
function decInt32Array(a: Int32Array, key: Uint8Array, val: Uint32Array, i: number): void { --a[key[i]]; }
function decInt32ArrayValue(a: Int32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (--a[key[i]]); }
function sumInt32Array(a: Int32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i] + 1] = val[i] + 1; }
function sumInt32ArrayValue(a: Int32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i] + 1] = val[i] + 1); }
function conditionalInt32Array(a: Int32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[i < 9 ? key[i] : 0] = val[i] + 2; }
function conditionalInt32ArrayValue(a: Int32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[i < 9 ? key[i] : 0] = val[i] + 2); }
function setUint32Array(a: Uint32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] + 1; }
function setUint32ArrayValue(a: Uint32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] + 1); }
function orUint32Array(a: Uint32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] | 0; }
function orUint32ArrayValue(a: Uint32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] | 0); }
function mulUint32Array(a: Uint32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] * 3; }
function mulUint32ArrayValue(a: Uint32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] * 3); }
function plainUint32Array(a: Uint32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i]; }
function plainUint32ArrayValue(a: Uint32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i]); }
function bigUint32Array(a: Uint32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] * val[i + 1] * 7; }
function bigUint32ArrayValue(a: Uint32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] * val[i + 1] * 7); }
function addUint32Array(a: Uint32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] += val[i] + 1; }
function addUint32ArrayValue(a: Uint32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] += val[i] + 1); }
function incUint32Array(a: Uint32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]]++; }
function incUint32ArrayValue(a: Uint32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]]++); }
function decUint32Array(a: Uint32Array, key: Uint8Array, val: Uint32Array, i: number): void { --a[key[i]]; }
function decUint32ArrayValue(a: Uint32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (--a[key[i]]); }
function sumUint32Array(a: Uint32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i] + 1] = val[i] + 1; }
function sumUint32ArrayValue(a: Uint32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i] + 1] = val[i] + 1); }
function conditionalUint32Array(a: Uint32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[i < 9 ? key[i] : 0] = val[i] + 2; }
function conditionalUint32ArrayValue(a: Uint32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[i < 9 ? key[i] : 0] = val[i] + 2); }
function setFloat32Array(a: Float32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] + 1; }
function setFloat32ArrayValue(a: Float32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] + 1); }
function orFloat32Array(a: Float32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] | 0; }
function orFloat32ArrayValue(a: Float32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] | 0); }
function mulFloat32Array(a: Float32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] * 3; }
function mulFloat32ArrayValue(a: Float32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] * 3); }
function plainFloat32Array(a: Float32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i]; }
function plainFloat32ArrayValue(a: Float32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i]); }
function bigFloat32Array(a: Float32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] * val[i + 1] * 7; }
function bigFloat32ArrayValue(a: Float32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] * val[i + 1] * 7); }
function addFloat32Array(a: Float32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] += val[i] + 1; }
function addFloat32ArrayValue(a: Float32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] += val[i] + 1); }
function incFloat32Array(a: Float32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]]++; }
function incFloat32ArrayValue(a: Float32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]]++); }
function decFloat32Array(a: Float32Array, key: Uint8Array, val: Uint32Array, i: number): void { --a[key[i]]; }
function decFloat32ArrayValue(a: Float32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (--a[key[i]]); }
function sumFloat32Array(a: Float32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i] + 1] = val[i] + 1; }
function sumFloat32ArrayValue(a: Float32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i] + 1] = val[i] + 1); }
function conditionalFloat32Array(a: Float32Array, key: Uint8Array, val: Uint32Array, i: number): void { a[i < 9 ? key[i] : 0] = val[i] + 2; }
function conditionalFloat32ArrayValue(a: Float32Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[i < 9 ? key[i] : 0] = val[i] + 2); }
function setFloat64Array(a: Float64Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] + 1; }
function setFloat64ArrayValue(a: Float64Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] + 1); }
function orFloat64Array(a: Float64Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] | 0; }
function orFloat64ArrayValue(a: Float64Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] | 0); }
function mulFloat64Array(a: Float64Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] * 3; }
function mulFloat64ArrayValue(a: Float64Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] * 3); }
function plainFloat64Array(a: Float64Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i]; }
function plainFloat64ArrayValue(a: Float64Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i]); }
function bigFloat64Array(a: Float64Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] = val[i] * val[i + 1] * 7; }
function bigFloat64ArrayValue(a: Float64Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] = val[i] * val[i + 1] * 7); }
function addFloat64Array(a: Float64Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]] += val[i] + 1; }
function addFloat64ArrayValue(a: Float64Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]] += val[i] + 1); }
function incFloat64Array(a: Float64Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i]]++; }
function incFloat64ArrayValue(a: Float64Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i]]++); }
function decFloat64Array(a: Float64Array, key: Uint8Array, val: Uint32Array, i: number): void { --a[key[i]]; }
function decFloat64ArrayValue(a: Float64Array, key: Uint8Array, val: Uint32Array, i: number): number { return (--a[key[i]]); }
function sumFloat64Array(a: Float64Array, key: Uint8Array, val: Uint32Array, i: number): void { a[key[i] + 1] = val[i] + 1; }
function sumFloat64ArrayValue(a: Float64Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[key[i] + 1] = val[i] + 1); }
function conditionalFloat64Array(a: Float64Array, key: Uint8Array, val: Uint32Array, i: number): void { a[i < 9 ? key[i] : 0] = val[i] + 2; }
function conditionalFloat64ArrayValue(a: Float64Array, key: Uint8Array, val: Uint32Array, i: number): number { return (a[i < 9 ? key[i] : 0] = val[i] + 2); }

for (const i of [0, 1, 2, 3, 4, 100]) {
  { const a = new Int8Array(5).fill(7), b = new Int8Array(5).fill(7); setInt8Array(a, keys, values, i); const v = setInt8ArrayValue(b, keys, values, i); row("set Int8Array " + i, a, "-"); row("set Int8Array value " + i, b, v); }
  { const a = new Int8Array(5).fill(7), b = new Int8Array(5).fill(7); orInt8Array(a, keys, values, i); const v = orInt8ArrayValue(b, keys, values, i); row("or Int8Array " + i, a, "-"); row("or Int8Array value " + i, b, v); }
  { const a = new Int8Array(5).fill(7), b = new Int8Array(5).fill(7); mulInt8Array(a, keys, values, i); const v = mulInt8ArrayValue(b, keys, values, i); row("mul Int8Array " + i, a, "-"); row("mul Int8Array value " + i, b, v); }
  { const a = new Int8Array(5).fill(7), b = new Int8Array(5).fill(7); plainInt8Array(a, keys, values, i); const v = plainInt8ArrayValue(b, keys, values, i); row("plain Int8Array " + i, a, "-"); row("plain Int8Array value " + i, b, v); }
  { const a = new Int8Array(5).fill(7), b = new Int8Array(5).fill(7); bigInt8Array(a, keys, values, i); const v = bigInt8ArrayValue(b, keys, values, i); row("big Int8Array " + i, a, "-"); row("big Int8Array value " + i, b, v); }
  { const a = new Int8Array(5).fill(7), b = new Int8Array(5).fill(7); addInt8Array(a, keys, values, i); const v = addInt8ArrayValue(b, keys, values, i); row("add Int8Array " + i, a, "-"); row("add Int8Array value " + i, b, v); }
  { const a = new Int8Array(5).fill(7), b = new Int8Array(5).fill(7); incInt8Array(a, keys, values, i); const v = incInt8ArrayValue(b, keys, values, i); row("inc Int8Array " + i, a, "-"); row("inc Int8Array value " + i, b, v); }
  { const a = new Int8Array(5).fill(7), b = new Int8Array(5).fill(7); decInt8Array(a, keys, values, i); const v = decInt8ArrayValue(b, keys, values, i); row("dec Int8Array " + i, a, "-"); row("dec Int8Array value " + i, b, v); }
  { const a = new Int8Array(5).fill(7), b = new Int8Array(5).fill(7); sumInt8Array(a, keys, values, i); const v = sumInt8ArrayValue(b, keys, values, i); row("sum Int8Array " + i, a, "-"); row("sum Int8Array value " + i, b, v); }
  { const a = new Int8Array(5).fill(7), b = new Int8Array(5).fill(7); conditionalInt8Array(a, keys, values, i); const v = conditionalInt8ArrayValue(b, keys, values, i); row("conditional Int8Array " + i, a, "-"); row("conditional Int8Array value " + i, b, v); }
  { const a = new Uint8Array(5).fill(7), b = new Uint8Array(5).fill(7); setUint8Array(a, keys, values, i); const v = setUint8ArrayValue(b, keys, values, i); row("set Uint8Array " + i, a, "-"); row("set Uint8Array value " + i, b, v); }
  { const a = new Uint8Array(5).fill(7), b = new Uint8Array(5).fill(7); orUint8Array(a, keys, values, i); const v = orUint8ArrayValue(b, keys, values, i); row("or Uint8Array " + i, a, "-"); row("or Uint8Array value " + i, b, v); }
  { const a = new Uint8Array(5).fill(7), b = new Uint8Array(5).fill(7); mulUint8Array(a, keys, values, i); const v = mulUint8ArrayValue(b, keys, values, i); row("mul Uint8Array " + i, a, "-"); row("mul Uint8Array value " + i, b, v); }
  { const a = new Uint8Array(5).fill(7), b = new Uint8Array(5).fill(7); plainUint8Array(a, keys, values, i); const v = plainUint8ArrayValue(b, keys, values, i); row("plain Uint8Array " + i, a, "-"); row("plain Uint8Array value " + i, b, v); }
  { const a = new Uint8Array(5).fill(7), b = new Uint8Array(5).fill(7); bigUint8Array(a, keys, values, i); const v = bigUint8ArrayValue(b, keys, values, i); row("big Uint8Array " + i, a, "-"); row("big Uint8Array value " + i, b, v); }
  { const a = new Uint8Array(5).fill(7), b = new Uint8Array(5).fill(7); addUint8Array(a, keys, values, i); const v = addUint8ArrayValue(b, keys, values, i); row("add Uint8Array " + i, a, "-"); row("add Uint8Array value " + i, b, v); }
  { const a = new Uint8Array(5).fill(7), b = new Uint8Array(5).fill(7); incUint8Array(a, keys, values, i); const v = incUint8ArrayValue(b, keys, values, i); row("inc Uint8Array " + i, a, "-"); row("inc Uint8Array value " + i, b, v); }
  { const a = new Uint8Array(5).fill(7), b = new Uint8Array(5).fill(7); decUint8Array(a, keys, values, i); const v = decUint8ArrayValue(b, keys, values, i); row("dec Uint8Array " + i, a, "-"); row("dec Uint8Array value " + i, b, v); }
  { const a = new Uint8Array(5).fill(7), b = new Uint8Array(5).fill(7); sumUint8Array(a, keys, values, i); const v = sumUint8ArrayValue(b, keys, values, i); row("sum Uint8Array " + i, a, "-"); row("sum Uint8Array value " + i, b, v); }
  { const a = new Uint8Array(5).fill(7), b = new Uint8Array(5).fill(7); conditionalUint8Array(a, keys, values, i); const v = conditionalUint8ArrayValue(b, keys, values, i); row("conditional Uint8Array " + i, a, "-"); row("conditional Uint8Array value " + i, b, v); }
  { const a = new Uint8ClampedArray(5).fill(7), b = new Uint8ClampedArray(5).fill(7); setUint8ClampedArray(a, keys, values, i); const v = setUint8ClampedArrayValue(b, keys, values, i); row("set Uint8ClampedArray " + i, a, "-"); row("set Uint8ClampedArray value " + i, b, v); }
  { const a = new Uint8ClampedArray(5).fill(7), b = new Uint8ClampedArray(5).fill(7); orUint8ClampedArray(a, keys, values, i); const v = orUint8ClampedArrayValue(b, keys, values, i); row("or Uint8ClampedArray " + i, a, "-"); row("or Uint8ClampedArray value " + i, b, v); }
  { const a = new Uint8ClampedArray(5).fill(7), b = new Uint8ClampedArray(5).fill(7); mulUint8ClampedArray(a, keys, values, i); const v = mulUint8ClampedArrayValue(b, keys, values, i); row("mul Uint8ClampedArray " + i, a, "-"); row("mul Uint8ClampedArray value " + i, b, v); }
  { const a = new Uint8ClampedArray(5).fill(7), b = new Uint8ClampedArray(5).fill(7); plainUint8ClampedArray(a, keys, values, i); const v = plainUint8ClampedArrayValue(b, keys, values, i); row("plain Uint8ClampedArray " + i, a, "-"); row("plain Uint8ClampedArray value " + i, b, v); }
  { const a = new Uint8ClampedArray(5).fill(7), b = new Uint8ClampedArray(5).fill(7); bigUint8ClampedArray(a, keys, values, i); const v = bigUint8ClampedArrayValue(b, keys, values, i); row("big Uint8ClampedArray " + i, a, "-"); row("big Uint8ClampedArray value " + i, b, v); }
  { const a = new Uint8ClampedArray(5).fill(7), b = new Uint8ClampedArray(5).fill(7); addUint8ClampedArray(a, keys, values, i); const v = addUint8ClampedArrayValue(b, keys, values, i); row("add Uint8ClampedArray " + i, a, "-"); row("add Uint8ClampedArray value " + i, b, v); }
  { const a = new Uint8ClampedArray(5).fill(7), b = new Uint8ClampedArray(5).fill(7); incUint8ClampedArray(a, keys, values, i); const v = incUint8ClampedArrayValue(b, keys, values, i); row("inc Uint8ClampedArray " + i, a, "-"); row("inc Uint8ClampedArray value " + i, b, v); }
  { const a = new Uint8ClampedArray(5).fill(7), b = new Uint8ClampedArray(5).fill(7); decUint8ClampedArray(a, keys, values, i); const v = decUint8ClampedArrayValue(b, keys, values, i); row("dec Uint8ClampedArray " + i, a, "-"); row("dec Uint8ClampedArray value " + i, b, v); }
  { const a = new Uint8ClampedArray(5).fill(7), b = new Uint8ClampedArray(5).fill(7); sumUint8ClampedArray(a, keys, values, i); const v = sumUint8ClampedArrayValue(b, keys, values, i); row("sum Uint8ClampedArray " + i, a, "-"); row("sum Uint8ClampedArray value " + i, b, v); }
  { const a = new Uint8ClampedArray(5).fill(7), b = new Uint8ClampedArray(5).fill(7); conditionalUint8ClampedArray(a, keys, values, i); const v = conditionalUint8ClampedArrayValue(b, keys, values, i); row("conditional Uint8ClampedArray " + i, a, "-"); row("conditional Uint8ClampedArray value " + i, b, v); }
  { const a = new Int16Array(5).fill(7), b = new Int16Array(5).fill(7); setInt16Array(a, keys, values, i); const v = setInt16ArrayValue(b, keys, values, i); row("set Int16Array " + i, a, "-"); row("set Int16Array value " + i, b, v); }
  { const a = new Int16Array(5).fill(7), b = new Int16Array(5).fill(7); orInt16Array(a, keys, values, i); const v = orInt16ArrayValue(b, keys, values, i); row("or Int16Array " + i, a, "-"); row("or Int16Array value " + i, b, v); }
  { const a = new Int16Array(5).fill(7), b = new Int16Array(5).fill(7); mulInt16Array(a, keys, values, i); const v = mulInt16ArrayValue(b, keys, values, i); row("mul Int16Array " + i, a, "-"); row("mul Int16Array value " + i, b, v); }
  { const a = new Int16Array(5).fill(7), b = new Int16Array(5).fill(7); plainInt16Array(a, keys, values, i); const v = plainInt16ArrayValue(b, keys, values, i); row("plain Int16Array " + i, a, "-"); row("plain Int16Array value " + i, b, v); }
  { const a = new Int16Array(5).fill(7), b = new Int16Array(5).fill(7); bigInt16Array(a, keys, values, i); const v = bigInt16ArrayValue(b, keys, values, i); row("big Int16Array " + i, a, "-"); row("big Int16Array value " + i, b, v); }
  { const a = new Int16Array(5).fill(7), b = new Int16Array(5).fill(7); addInt16Array(a, keys, values, i); const v = addInt16ArrayValue(b, keys, values, i); row("add Int16Array " + i, a, "-"); row("add Int16Array value " + i, b, v); }
  { const a = new Int16Array(5).fill(7), b = new Int16Array(5).fill(7); incInt16Array(a, keys, values, i); const v = incInt16ArrayValue(b, keys, values, i); row("inc Int16Array " + i, a, "-"); row("inc Int16Array value " + i, b, v); }
  { const a = new Int16Array(5).fill(7), b = new Int16Array(5).fill(7); decInt16Array(a, keys, values, i); const v = decInt16ArrayValue(b, keys, values, i); row("dec Int16Array " + i, a, "-"); row("dec Int16Array value " + i, b, v); }
  { const a = new Int16Array(5).fill(7), b = new Int16Array(5).fill(7); sumInt16Array(a, keys, values, i); const v = sumInt16ArrayValue(b, keys, values, i); row("sum Int16Array " + i, a, "-"); row("sum Int16Array value " + i, b, v); }
  { const a = new Int16Array(5).fill(7), b = new Int16Array(5).fill(7); conditionalInt16Array(a, keys, values, i); const v = conditionalInt16ArrayValue(b, keys, values, i); row("conditional Int16Array " + i, a, "-"); row("conditional Int16Array value " + i, b, v); }
  { const a = new Uint16Array(5).fill(7), b = new Uint16Array(5).fill(7); setUint16Array(a, keys, values, i); const v = setUint16ArrayValue(b, keys, values, i); row("set Uint16Array " + i, a, "-"); row("set Uint16Array value " + i, b, v); }
  { const a = new Uint16Array(5).fill(7), b = new Uint16Array(5).fill(7); orUint16Array(a, keys, values, i); const v = orUint16ArrayValue(b, keys, values, i); row("or Uint16Array " + i, a, "-"); row("or Uint16Array value " + i, b, v); }
  { const a = new Uint16Array(5).fill(7), b = new Uint16Array(5).fill(7); mulUint16Array(a, keys, values, i); const v = mulUint16ArrayValue(b, keys, values, i); row("mul Uint16Array " + i, a, "-"); row("mul Uint16Array value " + i, b, v); }
  { const a = new Uint16Array(5).fill(7), b = new Uint16Array(5).fill(7); plainUint16Array(a, keys, values, i); const v = plainUint16ArrayValue(b, keys, values, i); row("plain Uint16Array " + i, a, "-"); row("plain Uint16Array value " + i, b, v); }
  { const a = new Uint16Array(5).fill(7), b = new Uint16Array(5).fill(7); bigUint16Array(a, keys, values, i); const v = bigUint16ArrayValue(b, keys, values, i); row("big Uint16Array " + i, a, "-"); row("big Uint16Array value " + i, b, v); }
  { const a = new Uint16Array(5).fill(7), b = new Uint16Array(5).fill(7); addUint16Array(a, keys, values, i); const v = addUint16ArrayValue(b, keys, values, i); row("add Uint16Array " + i, a, "-"); row("add Uint16Array value " + i, b, v); }
  { const a = new Uint16Array(5).fill(7), b = new Uint16Array(5).fill(7); incUint16Array(a, keys, values, i); const v = incUint16ArrayValue(b, keys, values, i); row("inc Uint16Array " + i, a, "-"); row("inc Uint16Array value " + i, b, v); }
  { const a = new Uint16Array(5).fill(7), b = new Uint16Array(5).fill(7); decUint16Array(a, keys, values, i); const v = decUint16ArrayValue(b, keys, values, i); row("dec Uint16Array " + i, a, "-"); row("dec Uint16Array value " + i, b, v); }
  { const a = new Uint16Array(5).fill(7), b = new Uint16Array(5).fill(7); sumUint16Array(a, keys, values, i); const v = sumUint16ArrayValue(b, keys, values, i); row("sum Uint16Array " + i, a, "-"); row("sum Uint16Array value " + i, b, v); }
  { const a = new Uint16Array(5).fill(7), b = new Uint16Array(5).fill(7); conditionalUint16Array(a, keys, values, i); const v = conditionalUint16ArrayValue(b, keys, values, i); row("conditional Uint16Array " + i, a, "-"); row("conditional Uint16Array value " + i, b, v); }
  { const a = new Int32Array(5).fill(7), b = new Int32Array(5).fill(7); setInt32Array(a, keys, values, i); const v = setInt32ArrayValue(b, keys, values, i); row("set Int32Array " + i, a, "-"); row("set Int32Array value " + i, b, v); }
  { const a = new Int32Array(5).fill(7), b = new Int32Array(5).fill(7); orInt32Array(a, keys, values, i); const v = orInt32ArrayValue(b, keys, values, i); row("or Int32Array " + i, a, "-"); row("or Int32Array value " + i, b, v); }
  { const a = new Int32Array(5).fill(7), b = new Int32Array(5).fill(7); mulInt32Array(a, keys, values, i); const v = mulInt32ArrayValue(b, keys, values, i); row("mul Int32Array " + i, a, "-"); row("mul Int32Array value " + i, b, v); }
  { const a = new Int32Array(5).fill(7), b = new Int32Array(5).fill(7); plainInt32Array(a, keys, values, i); const v = plainInt32ArrayValue(b, keys, values, i); row("plain Int32Array " + i, a, "-"); row("plain Int32Array value " + i, b, v); }
  { const a = new Int32Array(5).fill(7), b = new Int32Array(5).fill(7); bigInt32Array(a, keys, values, i); const v = bigInt32ArrayValue(b, keys, values, i); row("big Int32Array " + i, a, "-"); row("big Int32Array value " + i, b, v); }
  { const a = new Int32Array(5).fill(7), b = new Int32Array(5).fill(7); addInt32Array(a, keys, values, i); const v = addInt32ArrayValue(b, keys, values, i); row("add Int32Array " + i, a, "-"); row("add Int32Array value " + i, b, v); }
  { const a = new Int32Array(5).fill(7), b = new Int32Array(5).fill(7); incInt32Array(a, keys, values, i); const v = incInt32ArrayValue(b, keys, values, i); row("inc Int32Array " + i, a, "-"); row("inc Int32Array value " + i, b, v); }
  { const a = new Int32Array(5).fill(7), b = new Int32Array(5).fill(7); decInt32Array(a, keys, values, i); const v = decInt32ArrayValue(b, keys, values, i); row("dec Int32Array " + i, a, "-"); row("dec Int32Array value " + i, b, v); }
  { const a = new Int32Array(5).fill(7), b = new Int32Array(5).fill(7); sumInt32Array(a, keys, values, i); const v = sumInt32ArrayValue(b, keys, values, i); row("sum Int32Array " + i, a, "-"); row("sum Int32Array value " + i, b, v); }
  { const a = new Int32Array(5).fill(7), b = new Int32Array(5).fill(7); conditionalInt32Array(a, keys, values, i); const v = conditionalInt32ArrayValue(b, keys, values, i); row("conditional Int32Array " + i, a, "-"); row("conditional Int32Array value " + i, b, v); }
  { const a = new Uint32Array(5).fill(7), b = new Uint32Array(5).fill(7); setUint32Array(a, keys, values, i); const v = setUint32ArrayValue(b, keys, values, i); row("set Uint32Array " + i, a, "-"); row("set Uint32Array value " + i, b, v); }
  { const a = new Uint32Array(5).fill(7), b = new Uint32Array(5).fill(7); orUint32Array(a, keys, values, i); const v = orUint32ArrayValue(b, keys, values, i); row("or Uint32Array " + i, a, "-"); row("or Uint32Array value " + i, b, v); }
  { const a = new Uint32Array(5).fill(7), b = new Uint32Array(5).fill(7); mulUint32Array(a, keys, values, i); const v = mulUint32ArrayValue(b, keys, values, i); row("mul Uint32Array " + i, a, "-"); row("mul Uint32Array value " + i, b, v); }
  { const a = new Uint32Array(5).fill(7), b = new Uint32Array(5).fill(7); plainUint32Array(a, keys, values, i); const v = plainUint32ArrayValue(b, keys, values, i); row("plain Uint32Array " + i, a, "-"); row("plain Uint32Array value " + i, b, v); }
  { const a = new Uint32Array(5).fill(7), b = new Uint32Array(5).fill(7); bigUint32Array(a, keys, values, i); const v = bigUint32ArrayValue(b, keys, values, i); row("big Uint32Array " + i, a, "-"); row("big Uint32Array value " + i, b, v); }
  { const a = new Uint32Array(5).fill(7), b = new Uint32Array(5).fill(7); addUint32Array(a, keys, values, i); const v = addUint32ArrayValue(b, keys, values, i); row("add Uint32Array " + i, a, "-"); row("add Uint32Array value " + i, b, v); }
  { const a = new Uint32Array(5).fill(7), b = new Uint32Array(5).fill(7); incUint32Array(a, keys, values, i); const v = incUint32ArrayValue(b, keys, values, i); row("inc Uint32Array " + i, a, "-"); row("inc Uint32Array value " + i, b, v); }
  { const a = new Uint32Array(5).fill(7), b = new Uint32Array(5).fill(7); decUint32Array(a, keys, values, i); const v = decUint32ArrayValue(b, keys, values, i); row("dec Uint32Array " + i, a, "-"); row("dec Uint32Array value " + i, b, v); }
  { const a = new Uint32Array(5).fill(7), b = new Uint32Array(5).fill(7); sumUint32Array(a, keys, values, i); const v = sumUint32ArrayValue(b, keys, values, i); row("sum Uint32Array " + i, a, "-"); row("sum Uint32Array value " + i, b, v); }
  { const a = new Uint32Array(5).fill(7), b = new Uint32Array(5).fill(7); conditionalUint32Array(a, keys, values, i); const v = conditionalUint32ArrayValue(b, keys, values, i); row("conditional Uint32Array " + i, a, "-"); row("conditional Uint32Array value " + i, b, v); }
  { const a = new Float32Array(5).fill(7), b = new Float32Array(5).fill(7); setFloat32Array(a, keys, values, i); const v = setFloat32ArrayValue(b, keys, values, i); row("set Float32Array " + i, a, "-"); row("set Float32Array value " + i, b, v); }
  { const a = new Float32Array(5).fill(7), b = new Float32Array(5).fill(7); orFloat32Array(a, keys, values, i); const v = orFloat32ArrayValue(b, keys, values, i); row("or Float32Array " + i, a, "-"); row("or Float32Array value " + i, b, v); }
  { const a = new Float32Array(5).fill(7), b = new Float32Array(5).fill(7); mulFloat32Array(a, keys, values, i); const v = mulFloat32ArrayValue(b, keys, values, i); row("mul Float32Array " + i, a, "-"); row("mul Float32Array value " + i, b, v); }
  { const a = new Float32Array(5).fill(7), b = new Float32Array(5).fill(7); plainFloat32Array(a, keys, values, i); const v = plainFloat32ArrayValue(b, keys, values, i); row("plain Float32Array " + i, a, "-"); row("plain Float32Array value " + i, b, v); }
  { const a = new Float32Array(5).fill(7), b = new Float32Array(5).fill(7); bigFloat32Array(a, keys, values, i); const v = bigFloat32ArrayValue(b, keys, values, i); row("big Float32Array " + i, a, "-"); row("big Float32Array value " + i, b, v); }
  { const a = new Float32Array(5).fill(7), b = new Float32Array(5).fill(7); addFloat32Array(a, keys, values, i); const v = addFloat32ArrayValue(b, keys, values, i); row("add Float32Array " + i, a, "-"); row("add Float32Array value " + i, b, v); }
  { const a = new Float32Array(5).fill(7), b = new Float32Array(5).fill(7); incFloat32Array(a, keys, values, i); const v = incFloat32ArrayValue(b, keys, values, i); row("inc Float32Array " + i, a, "-"); row("inc Float32Array value " + i, b, v); }
  { const a = new Float32Array(5).fill(7), b = new Float32Array(5).fill(7); decFloat32Array(a, keys, values, i); const v = decFloat32ArrayValue(b, keys, values, i); row("dec Float32Array " + i, a, "-"); row("dec Float32Array value " + i, b, v); }
  { const a = new Float32Array(5).fill(7), b = new Float32Array(5).fill(7); sumFloat32Array(a, keys, values, i); const v = sumFloat32ArrayValue(b, keys, values, i); row("sum Float32Array " + i, a, "-"); row("sum Float32Array value " + i, b, v); }
  { const a = new Float32Array(5).fill(7), b = new Float32Array(5).fill(7); conditionalFloat32Array(a, keys, values, i); const v = conditionalFloat32ArrayValue(b, keys, values, i); row("conditional Float32Array " + i, a, "-"); row("conditional Float32Array value " + i, b, v); }
  { const a = new Float64Array(5).fill(7), b = new Float64Array(5).fill(7); setFloat64Array(a, keys, values, i); const v = setFloat64ArrayValue(b, keys, values, i); row("set Float64Array " + i, a, "-"); row("set Float64Array value " + i, b, v); }
  { const a = new Float64Array(5).fill(7), b = new Float64Array(5).fill(7); orFloat64Array(a, keys, values, i); const v = orFloat64ArrayValue(b, keys, values, i); row("or Float64Array " + i, a, "-"); row("or Float64Array value " + i, b, v); }
  { const a = new Float64Array(5).fill(7), b = new Float64Array(5).fill(7); mulFloat64Array(a, keys, values, i); const v = mulFloat64ArrayValue(b, keys, values, i); row("mul Float64Array " + i, a, "-"); row("mul Float64Array value " + i, b, v); }
  { const a = new Float64Array(5).fill(7), b = new Float64Array(5).fill(7); plainFloat64Array(a, keys, values, i); const v = plainFloat64ArrayValue(b, keys, values, i); row("plain Float64Array " + i, a, "-"); row("plain Float64Array value " + i, b, v); }
  { const a = new Float64Array(5).fill(7), b = new Float64Array(5).fill(7); bigFloat64Array(a, keys, values, i); const v = bigFloat64ArrayValue(b, keys, values, i); row("big Float64Array " + i, a, "-"); row("big Float64Array value " + i, b, v); }
  { const a = new Float64Array(5).fill(7), b = new Float64Array(5).fill(7); addFloat64Array(a, keys, values, i); const v = addFloat64ArrayValue(b, keys, values, i); row("add Float64Array " + i, a, "-"); row("add Float64Array value " + i, b, v); }
  { const a = new Float64Array(5).fill(7), b = new Float64Array(5).fill(7); incFloat64Array(a, keys, values, i); const v = incFloat64ArrayValue(b, keys, values, i); row("inc Float64Array " + i, a, "-"); row("inc Float64Array value " + i, b, v); }
  { const a = new Float64Array(5).fill(7), b = new Float64Array(5).fill(7); decFloat64Array(a, keys, values, i); const v = decFloat64ArrayValue(b, keys, values, i); row("dec Float64Array " + i, a, "-"); row("dec Float64Array value " + i, b, v); }
  { const a = new Float64Array(5).fill(7), b = new Float64Array(5).fill(7); sumFloat64Array(a, keys, values, i); const v = sumFloat64ArrayValue(b, keys, values, i); row("sum Float64Array " + i, a, "-"); row("sum Float64Array value " + i, b, v); }
  { const a = new Float64Array(5).fill(7), b = new Float64Array(5).fill(7); conditionalFloat64Array(a, keys, values, i); const v = conditionalFloat64ArrayValue(b, keys, values, i); row("conditional Float64Array " + i, a, "-"); row("conditional Float64Array value " + i, b, v); }
}
export {};
