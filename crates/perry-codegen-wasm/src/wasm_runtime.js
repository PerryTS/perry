// Perry WASM Runtime Bridge
// Provides JavaScript runtime functions imported by the WASM module.
// Handles NaN-boxing, string management, handle store, and browser API access.

// NaN-boxing constants (matching perry-runtime/src/value.rs)
const __hostGlobal = globalThis;
// The program shares the host Math and JSON and may replace their members (#15104).
// The glue's own arithmetic and formatting call the originals, captured before any
// program code runs. The math_* / json_* bridges keep reading the live members: a call
// bound to the intrinsic still reaches a replacement the compiler cannot see (eval).
const __Math = Object.fromEntries(Object.getOwnPropertyNames(Math).map((k) => [k, Math[k]]));
const __JSON = { parse: JSON.parse, stringify: JSON.stringify };

// The runtime calls functions and checks own keys through these: a program may overwrite
// `Function.prototype.call` / `apply`, `Object.prototype.hasOwnProperty` or `Reflect.apply`.
const __reflectApply = Reflect.apply;
const __hasOwn = Function.prototype.call.bind(Object.prototype.hasOwnProperty);

const TAG_UNDEFINED = 0x7FFC_0000_0000_0001n;
const TAG_NULL      = 0x7FFC_0000_0000_0002n;
const TAG_FALSE     = 0x7FFC_0000_0000_0003n;
const TAG_TRUE      = 0x7FFC_0000_0000_0004n;
const STRING_TAG    = 0x7FFFn;
const POINTER_TAG   = 0x7FFDn;
const INT32_TAG     = 0x7FFEn;

// f64 <-> u64 conversion via shared buffer
const _convBuf = new ArrayBuffer(8);
const _f64 = new Float64Array(_convBuf);
const _u64 = new BigUint64Array(_convBuf);

function f64ToU64(f) { _f64[0] = f; return _u64[0]; }
function u64ToF64(u) { _u64[0] = u; return _f64[0]; }

// Issue #1035: pad a BigInt arg list to match the WASM function's declared arity.
// Missing trailing slots correspond to TS optional params the caller omitted; the
// WASM ABI expects an i64 (BigInt) per declared slot, so we fill with TAG_UNDEFINED.
// Without this, V8/SpiderMonkey auto-coerce `undefined` via BigInt(undefined) and
// throw "Cannot convert undefined to a BigInt". `prefix` is the count of leading
// args already on the call (e.g. 1 for the receiver, or closure capture count).
// A function with a rest parameter exports its slot as `__wasm_rest_<index>`; the
// arguments from that slot on become one array, as a direct call packs them. The last
// `caps` arguments are a class's captures, the constructor's last parameters.
function __padBigintArgs(fn, prefix, bigintArgs, caps = 0) {
  const rest = wasmInstance?.exports['__wasm_rest_' + fn.name];
  const captures = bigintArgs.splice(bigintArgs.length - caps);
  if (rest) {
    const at = __Math.max(0, rest.value - (prefix | 0));
    while (bigintArgs.length < at) bigintArgs.push(TAG_UNDEFINED);
    bigintArgs.push(__jsValueToBits(bigintArgs.splice(at).map(__bitsToJsValue)));
  } else if (caps > 0) {
    const own = fn.length - (prefix | 0) - caps;
    while (bigintArgs.length < own) bigintArgs.push(TAG_UNDEFINED);
    bigintArgs.length = own;
  }
  bigintArgs.push(...captures);
  const need = __Math.max(0, (fn.length | 0) - (prefix | 0));
  while (bigintArgs.length < need) bigintArgs.push(TAG_UNDEFINED);
  return bigintArgs;
}

// NaN-box helpers
function nanboxString(id) {
  return u64ToF64((STRING_TAG << 48n) | BigInt(id));
}
function nanboxPointer(id) {
  return u64ToF64((POINTER_TAG << 48n) | BigInt(id));
}
function isString(val) {
  return (f64ToU64(val) >> 48n) === STRING_TAG;
}
function isPointer(val) {
  return (f64ToU64(val) >> 48n) === POINTER_TAG;
}
function getStringId(val) {
  return Number(f64ToU64(val) & 0xFFFFFFFFn);
}
function getPointerId(val) {
  return Number(f64ToU64(val) & 0xFFFFFFFFn);
}
function isUndefined(val) { return f64ToU64(val) === TAG_UNDEFINED; }
function isNull(val) { return f64ToU64(val) === TAG_NULL; }
function isTrue(val) { return f64ToU64(val) === TAG_TRUE; }
function isFalse(val) { return f64ToU64(val) === TAG_FALSE; }

// String table — maps string_id (index) to JS string
const stringTable = [];

// Handle store — maps handle_id to JS objects/arrays/closures/etc.
const handleStore = new Map();
let nextHandleId = 1;
const objectHandles = new WeakMap();
// A Map, not the WeakMap: a registered symbol cannot be a weak key.
const symbolHandles = new Map();

function allocHandle(obj) {
  const reference = obj !== null && (typeof obj === 'object' || typeof obj === 'function');
  if (reference && objectHandles.has(obj)) return objectHandles.get(obj);
  if (typeof obj === 'symbol' && symbolHandles.has(obj)) return symbolHandles.get(obj);
  const id = nextHandleId++;
  if (reference) objectHandles.set(obj, id);
  else if (typeof obj === 'symbol') symbolHandles.set(obj, id);
  handleStore.set(id, obj);
  return id;
}
function getHandle(val) {
  if (!isPointer(val)) return undefined;
  return handleStore.get(getPointerId(val));
}
function getHandleId(val) {
  return getPointerId(val);
}

// Convert a NaN-boxed f64 value to a JS value
function toJsValue(val) {
  const bits = f64ToU64(val);
  if (bits === TAG_UNDEFINED) return undefined;
  if (bits === TAG_NULL) return null;
  if (bits === TAG_TRUE) return true;
  if (bits === TAG_FALSE) return false;
  const tag = bits >> 48n;
  if (tag === STRING_TAG) return stringTable[Number(bits & 0xFFFFFFFFn)];
  if (tag === POINTER_TAG) {
    const obj = handleStore.get(Number(bits & 0xFFFFFFFFn));
    if (obj !== undefined) return obj;
  }
  return val; // plain number
}

// Convert a JS value to a NaN-boxed f64
function fromJsValue(v) {
  if (v === undefined) return u64ToF64(TAG_UNDEFINED);
  if (v === null) return u64ToF64(TAG_NULL);
  if (v === true) return u64ToF64(TAG_TRUE);
  if (v === false) return u64ToF64(TAG_FALSE);
  if (typeof v === 'number') return v;
  if (typeof v === 'string') {
    const id = stringTable.length;
    stringTable.push(v);
    return nanboxString(id);
  }
  // Object/Array/Function — store as handle
  const id = allocHandle(v);
  return nanboxPointer(id);
}

// globalThis as a NaN-boxed value, boxed once: each fromJsValue of an object takes a
// handle that is never released, so boxing it per read grows handleStore without bound
// in an async loop that reads builtins.
let __globalThisBoxed;
function globalThisValue() {
  if (__globalThisBoxed === undefined) __globalThisBoxed = fromJsValue(__hostGlobal);
  return __globalThisBoxed;
}

// Get string from NaN-boxed value (supports both string tag and pointer to string)
function getString(val) {
  if (isString(val)) return stringTable[getStringId(val)];
  const js = toJsValue(val);
  return String(js);
}

let wasmMemory = null;
let wasmInstance = null;

// Expose NaN-box conversion for FFI bridge (bloom_glue.js etc.)
// These allow external code to convert between Perry's NaN-boxed i64 values and JS values.
globalThis.__perryToJsValue = function(nanboxedF64) { return toJsValue(nanboxedF64); };
globalThis.__perryFromJsValue = function(jsValue) { return fromJsValue(jsValue); };
globalThis.__perryI64ToF64 = function(i64BigInt) { return u64ToF64(i64BigInt); };
globalThis.__perryF64ToI64 = function(f64Val) { return f64ToU64(f64Val); };
// BigInt-native helpers (Issue #133 item 5). Prefer these on Firefox/Safari:
// going through f64 loses NaN-box tag payloads when the Number crosses a JS
// function-call boundary (SpiderMonkey collapses foreign NaNs to the canonical
// 0x7FF8_0000_0000_0000). __perry*Bits helpers skip the f64 round-trip entirely.
// __perryJsValueToBits(v) -> BigInt (raw NaN-box bits, ready to pass to a WASM
// i64 export). __perryBitsToJsValue(bits) -> JS value (handle, string, number, …).
globalThis.__perryJsValueToBits = function(v) { return __jsValueToBits(v); };
globalThis.__perryBitsToJsValue = function(bits) { return __bitsToJsValue(bits); };

// Build the import object for WASM instantiation
function buildImports() {
  return {
    rt: {
      // ===== Core (Phase 0) =====

      string_new: (offset, len) => {
        const bytes = new Uint8Array(wasmMemory.buffer, offset, len);
        stringTable.push(new TextDecoder().decode(bytes));
      },
      console_log: (val) => { console.log(toJsValue(val)); },
      console_warn: (val) => { console.warn(toJsValue(val)); },
      console_error: (val) => { console.error(toJsValue(val)); },

      string_concat: (a, b) => {
        const s = stringTable[getStringId(a)] + stringTable[getStringId(b)];
        stringTable.push(s);
        return nanboxString(stringTable.length - 1);
      },
      js_add: (a, b) => fromJsValue(toJsValue(a) + toJsValue(b)),
      string_eq: (a, b) => stringTable[getStringId(a)] === stringTable[getStringId(b)] ? 1 : 0,
      string_len: (val) => {
        if (isString(val)) return stringTable[getStringId(val)].length;
        // Array length
        const obj = getHandle(val);
        if (Array.isArray(obj)) return obj.length;
        return 0;
      },
      jsvalue_to_string: (val) => {
        stringTable.push(String(toJsValue(val)));
        return nanboxString(stringTable.length - 1);
      },
      jsvalue_to_template_string: (val) => {
        stringTable.push(`${toJsValue(val)}`);
        return nanboxString(stringTable.length - 1);
      },
      is_truthy: (val) => {
        const bits = f64ToU64(val);
        if (bits === TAG_FALSE || bits === TAG_NULL || bits === TAG_UNDEFINED) return 0;
        if (bits === TAG_TRUE) return 1;
        const tag = bits >> 48n;
        if (tag === STRING_TAG) return stringTable[Number(bits & 0xFFFFFFFFn)].length > 0 ? 1 : 0;
        if (tag === POINTER_TAG) return 1; // objects are truthy
        return (val === 0 || Number.isNaN(val)) ? 0 : 1;
      },
      js_strict_eq: (a, b) => toJsValue(a) === toJsValue(b) ? 1 : 0,

      // Math
      math_floor: (x) => Math.floor(x),
      math_ceil: (x) => Math.ceil(x),
      math_round: (x) => Math.round(x),
      math_abs: (x) => Math.abs(x),
      math_sqrt: (x) => Math.sqrt(x),
      math_pow: (base, exp) => Math.pow(base, exp),
      math_random: () => Math.random(),
      math_log: (x) => Math.log(x),
      date_now: () => Date.now(),
      js_typeof: (val) => {
        const t = __typeOf(toJsValue(val));
        stringTable.push(t);
        return nanboxString(stringTable.length - 1);
      },
      math_min: (a, b) => Math.min(a, b),
      math_max: (a, b) => Math.max(a, b),
      parse_int: (val) => {
        const s = isString(val) ? stringTable[getStringId(val)] : String(toJsValue(val));
        return parseInt(s, 10);
      },
      parse_float: (val) => {
        const s = isString(val) ? stringTable[getStringId(val)] : String(toJsValue(val));
        return parseFloat(s);
      },

      // Phase 0 fixes
      js_mod: (a, b) => a % b,
      is_null_or_undefined: (val) => {
        const bits = f64ToU64(val);
        return (bits === TAG_NULL || bits === TAG_UNDEFINED) ? 1 : 0;
      },

      // ===== Phase 1: Objects =====

      object_new: () => nanboxPointer(allocHandle({})),

      // object_set(handle, key_str, value) -> handle (for chaining)
      object_set: (handle, key, value) => {
        const obj = getHandle(handle);
        if (obj) obj[getString(key)] = toJsValue(value);
        return handle;
      },
      object_get: (handle, key) => {
        const obj = getHandle(handle);
        if (!obj) return u64ToF64(TAG_UNDEFINED);
        return fromJsValue(obj[getString(key)]);
      },
      object_get_dynamic: (handle, key) => {
        const obj = getHandle(handle);
        if (!obj) return u64ToF64(TAG_UNDEFINED);
        const k = toJsValue(key);
        return fromJsValue(obj[k]);
      },
      object_set_dynamic: (handle, key, value) => {
        const obj = getHandle(handle);
        if (obj) obj[toJsValue(key)] = toJsValue(value);
      },
      object_delete: (handle, key) => {
        const obj = getHandle(handle);
        if (obj) delete obj[getString(key)];
      },
      object_delete_dynamic: (handle, key) => {
        const obj = getHandle(handle);
        if (obj) delete obj[toJsValue(key)];
      },
      object_keys: (handle) => {
        const obj = getHandle(handle);
        return nanboxPointer(allocHandle(obj ? Object.keys(obj) : []));
      },
      object_values: (handle) => {
        const obj = getHandle(handle);
        return nanboxPointer(allocHandle(obj ? Object.keys(obj).map(k => obj[k]) : []));
      },
      object_entries: (handle) => {
        const obj = getHandle(handle);
        return nanboxPointer(allocHandle(obj ? Object.entries(obj) : []));
      },
      object_has_property: (handle, key) => {
        const obj = getHandle(handle);
        if (!obj) return 0;
        const k = toJsValue(key);
        return (k in obj) ? 1 : 0;
      },
      // object_assign(target, source) -> target handle
      object_assign: (target, source) => {
        const rawTarget = toJsValue(target);
        if (rawTarget == null) throw new TypeError('Cannot convert undefined or null to object');
        const t = Object(rawTarget);
        const s = toJsValue(source);
        if (s != null) Object.assign(t, s);
        return isPointer(target) ? target : fromJsValue(t);
      },

      // ===== Phase 1: Arrays =====

      array_new: () => nanboxPointer(allocHandle([])),

      // `new Array(x)` — ES2015 §22.1.1: a single NUMBER argument is a
      // length (must be a non-negative integer < 2^32), anything else is a
      // one-element array. Mirrors js_array_constructor_single in the
      // native runtime.
      array_constructor_single: (value) => {
        const v = toJsValue(value);
        if (typeof v === 'number') {
          if (!Number.isInteger(v) || v < 0 || v > 0xFFFFFFFF) {
            throw new RangeError('Invalid array length');
          }
          return nanboxPointer(allocHandle(new Array(v)));
        }
        return nanboxPointer(allocHandle([v]));
      },

      // array_push(handle, value) -> handle (for chaining)
      array_push: (handle, value) => {
        const arr = getHandle(handle);
        if (arr) arr.push(toJsValue(value));
        return handle;
      },
      array_pop: (handle) => {
        const arr = getHandle(handle);
        if (!arr || arr.length === 0) return u64ToF64(TAG_UNDEFINED);
        return fromJsValue(arr.pop());
      },
      array_get: (handle, index) => {
        const arr = getHandle(handle);
        if (!arr) return u64ToF64(TAG_UNDEFINED);
        const i = typeof index === 'number' ? index : toJsValue(index);
        return fromJsValue(arr[i]);
      },
      array_set: (handle, index, value) => {
        const arr = getHandle(handle);
        if (arr) arr[typeof index === 'number' ? index : toJsValue(index)] = toJsValue(value);
      },
      array_length: (handle) => {
        const arr = getHandle(handle);
        return arr ? arr.length : 0;
      },
      array_slice: (handle, start, end) => {
        const arr = getHandle(handle);
        if (!arr) return nanboxPointer(allocHandle([]));
        const s = typeof start === 'number' ? start : 0;
        const e = isUndefined(end) ? undefined : (typeof end === 'number' ? end : toJsValue(end));
        return nanboxPointer(allocHandle(arr.slice(s, e)));
      },
      array_splice: (handle, start, deleteCount) => {
        const arr = getHandle(handle);
        if (!arr) return nanboxPointer(allocHandle([]));
        const s = typeof start === 'number' ? start : 0;
        const dc = isUndefined(deleteCount) ? arr.length - s : deleteCount;
        return nanboxPointer(allocHandle(arr.splice(s, dc)));
      },
      array_shift: (handle) => {
        const arr = getHandle(handle);
        if (!arr || arr.length === 0) return u64ToF64(TAG_UNDEFINED);
        return fromJsValue(arr.shift());
      },
      array_unshift: (handle, value) => {
        const arr = getHandle(handle);
        if (arr) arr.unshift(toJsValue(value));
      },
      array_join: (handle, separator) => {
        const arr = getHandle(handle);
        if (!arr) return nanboxString(allocHandle(''));
        const sep = getString(separator);
        const result = arr.map(v => typeof v === 'object' && v !== null ? __JSON.stringify(v) : String(v)).join(sep);
        stringTable.push(result);
        return nanboxString(stringTable.length - 1);
      },
      array_index_of: (handle, value) => {
        const arr = getHandle(handle);
        if (!arr) return -1;
        const v = toJsValue(value);
        return arr.indexOf(v);
      },
      array_includes: (handle, value) => {
        const arr = getHandle(handle);
        if (!arr) return 0;
        return arr.includes(toJsValue(value)) ? 1 : 0;
      },
      array_concat: (h1, h2) => {
        const a1 = getHandle(h1) || [];
        const a2 = getHandle(h2) || [];
        return nanboxPointer(allocHandle(a1.concat(a2)));
      },
      array_reverse: (handle) => {
        const arr = getHandle(handle);
        if (arr) arr.reverse();
        return handle;
      },
      array_flat: (handle) => {
        const arr = getHandle(handle);
        return nanboxPointer(allocHandle(arr ? arr.flat() : []));
      },
      array_is_array: (val) => {
        if (!isPointer(val)) return 0;
        const obj = getHandle(val);
        return Array.isArray(obj) ? 1 : 0;
      },
      array_from: (val) => {
        const v = toJsValue(val);
        return nanboxPointer(allocHandle(Array.from(v)));
      },
      array_push_spread: (target, source) => {
        const t = getHandle(target);
        const s = getHandle(source);
        if (t && s) t.push(...s);
        return target;
      },

      // ===== Phase 1: String methods =====

      string_charAt: (str, idx) => {
        const s = stringTable[getStringId(str)];
        stringTable.push(s.charAt(idx));
        return nanboxString(stringTable.length - 1);
      },
      string_substring: (str, start, end) => {
        const s = stringTable[getStringId(str)];
        stringTable.push(s.substring(start, end));
        return nanboxString(stringTable.length - 1);
      },
      string_indexOf: (str, search) => {
        return stringTable[getStringId(str)].indexOf(stringTable[getStringId(search)]);
      },
      string_slice: (str, start, end) => {
        const s = stringTable[getStringId(str)];
        stringTable.push(s.slice(start, end));
        return nanboxString(stringTable.length - 1);
      },
      string_toLowerCase: (str) => {
        stringTable.push(stringTable[getStringId(str)].toLowerCase());
        return nanboxString(stringTable.length - 1);
      },
      string_toUpperCase: (str) => {
        stringTable.push(stringTable[getStringId(str)].toUpperCase());
        return nanboxString(stringTable.length - 1);
      },
      string_trim: (str) => {
        stringTable.push(stringTable[getStringId(str)].trim());
        return nanboxString(stringTable.length - 1);
      },
      string_includes: (str, search) => {
        return stringTable[getStringId(str)].includes(stringTable[getStringId(search)]) ? 1 : 0;
      },
      string_startsWith: (str, search) => {
        return stringTable[getStringId(str)].startsWith(stringTable[getStringId(search)]) ? 1 : 0;
      },
      string_endsWith: (str, search) => {
        return stringTable[getStringId(str)].endsWith(stringTable[getStringId(search)]) ? 1 : 0;
      },
      string_replace: (str, pattern, replacement) => {
        const s = stringTable[getStringId(str)];
        // pattern might be a regex handle or a string
        let p, r;
        if (isPointer(pattern)) {
          p = getHandle(pattern); // RegExp object
        } else {
          p = getString(pattern);
        }
        r = getString(replacement);
        stringTable.push(s.replace(p, r));
        return nanboxString(stringTable.length - 1);
      },
      string_split: (str, delim) => {
        const s = stringTable[getStringId(str)];
        const d = getString(delim);
        return nanboxPointer(allocHandle(s.split(d)));
      },
      string_fromCharCode: (code) => {
        stringTable.push(String.fromCharCode(code));
        return nanboxString(stringTable.length - 1);
      },
      string_padStart: (str, len, fill) => {
        const s = stringTable[getStringId(str)];
        stringTable.push(s.padStart(len, getString(fill)));
        return nanboxString(stringTable.length - 1);
      },
      string_padEnd: (str, len, fill) => {
        const s = stringTable[getStringId(str)];
        stringTable.push(s.padEnd(len, getString(fill)));
        return nanboxString(stringTable.length - 1);
      },
      string_repeat: (str, count) => {
        stringTable.push(stringTable[getStringId(str)].repeat(count));
        return nanboxString(stringTable.length - 1);
      },
      string_match: (str, regex) => {
        const s = stringTable[getStringId(str)];
        const re = isPointer(regex) ? getHandle(regex) : new RegExp(getString(regex));
        const result = s.match(re);
        if (!result) return u64ToF64(TAG_NULL);
        return nanboxPointer(allocHandle(Array.from(result)));
      },
      math_log2: (x) => Math.log2(x),
      math_log10: (x) => Math.log10(x),

      // ===== Phase 2: Closures =====

      // closure_new(func_table_idx, capture_count) -> handle
      closure_new: (funcIdx, captureCount) => {
        return nanboxPointer(allocHandle(new __PerryClosure(funcIdx, captureCount)));
      },
      // closure_set_capture(handle, idx, value) -> handle (chaining)
      // value is NaN-boxed f64 — convert to BigInt for WASM i64 ABI
      closure_set_capture: (handle, idx, value) => {
        const c = getHandle(handle);
        if (c) c.captures[idx | 0] = f64ToU64(value); // store as BigInt for i64 WASM calls
        return handle;
      },
      // closure_call_N(handle, args...) -> result
      // WASM functions use i64 (BigInt) params/returns. Captures are already BigInt.
      // Args (a0, a1, ...) are NaN-boxed f64 from the old rt: import ABI — convert via f64ToU64.
      // Return is BigInt from WASM — convert back to f64 via u64ToF64.
      closure_call_0: (handle) => {
        const c = getHandle(handle);
        if (!c || !wasmInstance) return u64ToF64(TAG_UNDEFINED);
        const fn = wasmInstance.exports.__indirect_function_table?.get(c.funcIdx | 0);
        if (!fn) return u64ToF64(TAG_UNDEFINED);
        // Pad for omitted TS optional params (Issue #1035).
        const padded = __padBigintArgs(fn, c.captures.length, []);
        return u64ToF64(fn(...c.captures, ...padded));
      },
      closure_call_1: (handle, a0) => {
        const c = getHandle(handle);
        if (!c || !wasmInstance) return u64ToF64(TAG_UNDEFINED);
        const fn = wasmInstance.exports.__indirect_function_table?.get(c.funcIdx | 0);
        if (!fn) return u64ToF64(TAG_UNDEFINED);
        const padded = __padBigintArgs(fn, c.captures.length, [f64ToU64(a0)]);
        return u64ToF64(fn(...c.captures, ...padded));
      },
      closure_call_2: (handle, a0, a1) => {
        const c = getHandle(handle);
        if (!c || !wasmInstance) return u64ToF64(TAG_UNDEFINED);
        const fn = wasmInstance.exports.__indirect_function_table?.get(c.funcIdx | 0);
        if (!fn) return u64ToF64(TAG_UNDEFINED);
        const padded = __padBigintArgs(fn, c.captures.length, [f64ToU64(a0), f64ToU64(a1)]);
        return u64ToF64(fn(...c.captures, ...padded));
      },
      closure_call_3: (handle, a0, a1, a2) => {
        const c = getHandle(handle);
        if (!c || !wasmInstance) return u64ToF64(TAG_UNDEFINED);
        const fn = wasmInstance.exports.__indirect_function_table?.get(c.funcIdx | 0);
        if (!fn) return u64ToF64(TAG_UNDEFINED);
        const padded = __padBigintArgs(fn, c.captures.length, [f64ToU64(a0), f64ToU64(a1), f64ToU64(a2)]);
        return u64ToF64(fn(...c.captures, ...padded));
      },
      // closure_call_spread(handle, args_array_handle) -> result
      closure_call_spread: (handle, argsHandle) => {
        const c = getHandle(handle);
        const args = getHandle(argsHandle) || [];
        if (!c || !wasmInstance) return u64ToF64(TAG_UNDEFINED);
        const fn = wasmInstance.exports.__indirect_function_table?.get(c.funcIdx | 0);
        if (!fn) return u64ToF64(TAG_UNDEFINED);
        const padded = __padBigintArgs(fn, c.captures.length, args.map(v => f64ToU64(fromJsValue(v))));
        return u64ToF64(fn(...c.captures, ...padded));
      },

      // ===== Phase 2: Array higher-order methods =====

      // Helper: call a closure/wasm function with an element
      // The closure is a handle, the callback takes (element, index, array)
      array_map: (handle, cbHandle) => {
        const arr = getHandle(handle);
        const cb = getHandle(cbHandle);
        if (!arr || !cb || !wasmInstance) return nanboxPointer(allocHandle([]));
        const fn = wasmInstance.exports.__indirect_function_table?.get(cb.funcIdx | 0);
        if (!fn) return nanboxPointer(allocHandle([]));
        const result = arr.map((v, i) => {
          const r = __invokeWasmCallback(fn, ...cb.captures, __jsValueToBits(v), __jsValueToBits(i), __jsValueToBits(arr));
          return __bitsToJsValue(r);
        });
        return nanboxPointer(allocHandle(result));
      },
      array_filter: (handle, cbHandle) => {
        const arr = getHandle(handle);
        const cb = getHandle(cbHandle);
        if (!arr || !cb || !wasmInstance) return nanboxPointer(allocHandle([]));
        const fn = wasmInstance.exports.__indirect_function_table?.get(cb.funcIdx | 0);
        if (!fn) return nanboxPointer(allocHandle([]));
        const result = arr.filter((v, i) => {
          const r = __invokeWasmCallback(fn, ...cb.captures, __jsValueToBits(v), __jsValueToBits(i), __jsValueToBits(arr));
          const rv = __bitsToJsValue(r);
          if (rv === true) return true;
          if (rv === false || rv === null || rv === undefined) return false;
          return !!rv;
        });
        return nanboxPointer(allocHandle(result));
      },
      array_forEach: (handle, cbHandle) => {
        const arr = getHandle(handle);
        const cb = getHandle(cbHandle);
        if (!arr || !cb || !wasmInstance) return;
        const fn = wasmInstance.exports.__indirect_function_table?.get(cb.funcIdx | 0);
        if (!fn) return;
        arr.forEach((v, i) => __invokeWasmCallback(fn, ...cb.captures, __jsValueToBits(v), __jsValueToBits(i), __jsValueToBits(arr)));
      },
      array_reduce: (handle, cbHandle, initial) => {
        const arr = getHandle(handle);
        const cb = getHandle(cbHandle);
        if (!arr || !cb || !wasmInstance) return u64ToF64(TAG_UNDEFINED);
        const fn = wasmInstance.exports.__indirect_function_table?.get(cb.funcIdx | 0);
        if (!fn) return u64ToF64(TAG_UNDEFINED);
        let acc = isUndefined(initial) ? __jsValueToBits(arr[0]) : f64ToU64(initial);
        const startIdx = isUndefined(initial) ? 1 : 0;
        for (let i = startIdx; i < arr.length; i++) {
          acc = __invokeWasmCallback(fn, ...cb.captures, acc, __jsValueToBits(arr[i]), __jsValueToBits(i), __jsValueToBits(arr));
        }
        return u64ToF64(acc);
      },
      array_find: (handle, cbHandle) => {
        const arr = getHandle(handle);
        const cb = getHandle(cbHandle);
        if (!arr || !cb || !wasmInstance) return u64ToF64(TAG_UNDEFINED);
        const fn = wasmInstance.exports.__indirect_function_table?.get(cb.funcIdx | 0);
        if (!fn) return u64ToF64(TAG_UNDEFINED);
        for (let i = 0; i < arr.length; i++) {
          const vBits = __jsValueToBits(arr[i]);
          const r = __invokeWasmCallback(fn, ...cb.captures, vBits, __jsValueToBits(i), __jsValueToBits(arr));
          if (__bitsToJsValue(r)) return fromJsValue(arr[i]);
        }
        return u64ToF64(TAG_UNDEFINED);
      },
      array_find_index: (handle, cbHandle) => {
        const arr = getHandle(handle);
        const cb = getHandle(cbHandle);
        if (!arr || !cb || !wasmInstance) return -1;
        const fn = wasmInstance.exports.__indirect_function_table?.get(cb.funcIdx | 0);
        if (!fn) return -1;
        for (let i = 0; i < arr.length; i++) {
          const r = __invokeWasmCallback(fn, ...cb.captures, __jsValueToBits(arr[i]), __jsValueToBits(i), __jsValueToBits(arr));
          if (__bitsToJsValue(r)) return i;
        }
        return -1;
      },
      array_sort: (handle, cbHandle) => {
        const arr = getHandle(handle);
        if (!arr) return handle;
        if (isUndefined(cbHandle) || isNull(cbHandle)) {
          arr.sort();
          return handle;
        }
        const cb = getHandle(cbHandle);
        if (!cb || !wasmInstance) { arr.sort(); return handle; }
        const fn = wasmInstance.exports.__indirect_function_table?.get(cb.funcIdx | 0);
        if (!fn) { arr.sort(); return handle; }
        arr.sort((a, b) => { const r = __invokeWasmCallback(fn, ...cb.captures, __jsValueToBits(a), __jsValueToBits(b)); return __bitsToJsValue(r); });
        return handle;
      },
      array_some: (handle, cbHandle) => {
        const arr = getHandle(handle);
        const cb = getHandle(cbHandle);
        if (!arr || !cb || !wasmInstance) return 0;
        const fn = wasmInstance.exports.__indirect_function_table?.get(cb.funcIdx | 0);
        if (!fn) return 0;
        return arr.some((v, i) => __bitsToJsValue(__invokeWasmCallback(fn, ...cb.captures, __jsValueToBits(v), __jsValueToBits(i), __jsValueToBits(arr)))) ? 1 : 0;
      },
      array_every: (handle, cbHandle) => {
        const arr = getHandle(handle);
        const cb = getHandle(cbHandle);
        if (!arr || !cb || !wasmInstance) return 0;
        const fn = wasmInstance.exports.__indirect_function_table?.get(cb.funcIdx | 0);
        if (!fn) return 0;
        return arr.every((v, i) => __bitsToJsValue(__invokeWasmCallback(fn, ...cb.captures, __jsValueToBits(v), __jsValueToBits(i), __jsValueToBits(arr)))) ? 1 : 0;
      },

      // ===== Phase 3: Classes =====

      // Class registry: class_name -> { methods: Map, statics: Map, parent: string|null }
      // class_new(class_name_str, field_count) -> handle
      class_new: (classNameVal, fieldCount) => {
        return nanboxPointer(allocHandle(__classInstance(getString(classNameVal))));
      },
      // class_set_method(class_id_str, method_name_str, func_table_idx, proto_kind)
      class_set_method: (classId, methodName, funcIdx, protoKind) => {
        const cls = getString(classId);
        const name = getString(methodName);
        if (!classMethodTable[cls]) classMethodTable[cls] = {};
        classMethodTable[cls][name] = new __FnInfo(name, 0, protoKind, funcIdx);
      },
      // class_call_method(handle, method_name_id, args_array_handle) -> result
      // method_name_id is a plain f64 string table index (not NaN-boxed).
      // WASM functions use i64 (BigInt) params/returns.
      class_call_method: (handle, methodNameId, argsHandle) => {
        const obj = getHandle(handle);
        const mname = stringTable[methodNameId | 0];
        // Try class method dispatch first
        if (obj && __classOf(obj)) {
          let cls = __classOf(obj);
          while (cls) {
            const methods = classMethodTable[cls];
            if (methods && mname in methods) {
              const fn = wasmInstance?.exports.__indirect_function_table?.get(methods[mname].funcIdx);
              if (fn) {
                const args = getHandle(argsHandle) || [];
                // Pad for omitted TS optional params (Issue #1035).
                const padded = __padBigintArgs(fn, 1, args.map(v => f64ToU64(fromJsValue(v))));
                return u64ToF64(fn(f64ToU64(handle), ...padded));
              }
            }
            cls = classParentTable[cls] || null;
          }
        }
        // Fallback: UI widget method dispatch
        // Map common method names to perry_ui_* bridge functions
        const uiMethodMap = {
          addChild: "perry_ui_widget_add_child", removeAllChildren: "perry_ui_widget_remove_all_children",
          setBackground: "perry_ui_set_background", setForeground: "perry_ui_set_foreground",
          setFontSize: "perry_ui_set_font_size", setFontWeight: "perry_ui_set_font_weight",
          setFontFamily: "perry_ui_set_font_family", setPadding: "perry_ui_set_padding",
          setFrame: "perry_ui_set_frame", setCornerRadius: "perry_ui_set_corner_radius",
          setBorder: "perry_ui_set_border", setOpacity: "perry_ui_set_opacity",
          setEnabled: "perry_ui_set_enabled", setTooltip: "perry_ui_set_tooltip",
          setControlSize: "perry_ui_set_control_size",
          animateOpacity: "perry_ui_animate_opacity", animatePosition: "perry_ui_animate_position",
          setOnClick: "perry_ui_set_on_click", setOnHover: "perry_ui_set_on_hover",
          setOnDoubleClick: "perry_ui_set_on_double_click",
          // State methods
          get: "perry_ui_state_get", set: "perry_ui_state_set",
          create: "perry_ui_state_create",
          bindText: "perry_ui_state_bind_text", bindTextNumeric: "perry_ui_state_bind_text_numeric",
          bindSlider: "perry_ui_state_bind_slider", bindToggle: "perry_ui_state_bind_toggle",
          bindVisibility: "perry_ui_state_bind_visibility", bindForEach: "perry_ui_state_bind_foreach",
          onChange: "perry_ui_state_on_change",
          // Text/Button ops
          setString: "perry_ui_text_set_string", setSelectable: "perry_ui_text_set_selectable",
          setBordered: "perry_ui_button_set_bordered", setTitle: "perry_ui_button_set_title",
          setTextColor: "perry_ui_button_set_text_color", setImage: "perry_ui_button_set_image",
          // Canvas
          fillRect: "perry_ui_canvas_fill_rect", strokeRect: "perry_ui_canvas_stroke_rect",
          clearRect: "perry_ui_canvas_clear_rect", fillGradient: "perry_ui_canvas_fill_gradient", setFillColor: "perry_ui_canvas_set_fill_color",
          setStrokeColor: "perry_ui_canvas_set_stroke_color", beginPath: "perry_ui_canvas_begin_path",
          moveTo: "perry_ui_canvas_move_to", lineTo: "perry_ui_canvas_line_to",
          arc: "perry_ui_canvas_arc", closePath: "perry_ui_canvas_close_path",
          fill: "perry_ui_canvas_fill", stroke: "perry_ui_canvas_stroke",
          setLineWidth: "perry_ui_canvas_set_line_width", fillText: "perry_ui_canvas_fill_text",
          setFont: "perry_ui_canvas_set_font", drawImage: "perry_ui_canvas_draw_image",
          // ScrollView
          setChild: "perry_ui_scrollview_set_child",
          // TextField
          focus: "perry_ui_textfield_focus",
          // Widget sizing
          setWidth: "perry_ui_widget_set_width", setHeight: "perry_ui_widget_set_height",
          matchParentWidth: "perry_ui_widget_match_parent_width",
          matchParentHeight: "perry_ui_widget_match_parent_height",
          setHidden: "perry_ui_set_widget_hidden",
          setEdgeInsets: "perry_ui_widget_set_edge_insets",
          setShadow: "perry_ui_widget_set_shadow",
          // App
          run: "perry_ui_app_run", setBody: "perry_ui_app_set_body",
        };
        const uiFnName = uiMethodMap[mname];
        if (uiFnName) {
          const fn = __perryUiDispatch[uiFnName];
          if (fn) {
            const args = getHandle(argsHandle) || [];
            // First arg to the UI function is the handle/object, rest are the call args
            const objVal = toJsValue(handle);
            // Check if any args are closures (POINTER_TAG) and keep them raw for callWasmClosure
            const closureMethods = new Set(["setOnClick","setOnHover","setOnDoubleClick","onChange","bindForEach","set"]);
            if (closureMethods.has(mname)) {
              const jsArgs = args.map(v => {
                const bits = f64ToU64(v);
                if ((bits >> 48n) === POINTER_TAG) return v;
                return toJsValue(v);
              });
              return fromJsValue(fn(objVal, ...jsArgs));
            }
            const jsArgs = args.map(v => toJsValue(v));
            return fromJsValue(fn(objVal, ...jsArgs));
          }
        }
        return u64ToF64(TAG_UNDEFINED);
      },
      class_get_field: (handle, name) => {
        const obj = getHandle(handle);
        if (!obj) return u64ToF64(TAG_UNDEFINED);
        const fname = getString(name);
        return fromJsValue(obj[fname]);
      },
      class_set_field: (handle, name, value) => {
        const obj = getHandle(handle);
        if (!obj) return;
        const fname = getString(name);
        obj[fname] = toJsValue(value);
      },
      class_set_static: (classId, name, value) => {
        const cls = getString(classId);
        if (!classStaticTable[cls]) classStaticTable[cls] = {};
        classStaticTable[cls][getString(name)] = toJsValue(value);
      },
      class_get_static: (classId, name) => {
        const cls = getString(classId);
        const statics = classStaticTable[cls];
        if (!statics) return u64ToF64(TAG_UNDEFINED);
        return fromJsValue(statics[getString(name)]);
      },
      class_instanceof: (handle, classId) => {
        const obj = getHandle(handle);
        if (!obj) return 0;
        let cls = __classOf(obj);
        const target = getString(classId);
        while (cls) {
          if (cls === target) return 1;
          cls = classParentTable[cls] || null;
        }
        return 0;
      },

      // ===== Phase 4: JSON =====

      json_parse: (str) => {
        try {
          const s = getString(str);
          return fromJsValue(JSON.parse(s));
        } catch (e) {
          if (tryDepth > 0) { currentException = fromJsValue(e); }
          return u64ToF64(TAG_UNDEFINED);
        }
      },
      json_stringify: (val) => {
        const js = toJsValue(val);
        stringTable.push(JSON.stringify(js));
        return nanboxString(stringTable.length - 1);
      },

      // ===== Phase 4: Map =====

      map_new: () => nanboxPointer(allocHandle(new Map())),
      map_set: (handle, key, value) => {
        const m = getHandle(handle);
        if (m) m.set(toJsValue(key), toJsValue(value));
      },
      map_get: (handle, key) => {
        const m = getHandle(handle);
        if (!m) return u64ToF64(TAG_UNDEFINED);
        return fromJsValue(m.get(toJsValue(key)));
      },
      map_has: (handle, key) => {
        const m = getHandle(handle);
        return m?.has(toJsValue(key)) ? 1 : 0;
      },
      map_delete: (handle, key) => {
        const m = getHandle(handle);
        if (m) m.delete(toJsValue(key));
      },
      map_size: (handle) => {
        const m = getHandle(handle);
        return m ? m.size : 0;
      },
      map_clear: (handle) => {
        const m = getHandle(handle);
        if (m) m.clear();
      },
      map_entries: (handle) => {
        const m = getHandle(handle);
        return nanboxPointer(allocHandle(m ? [...m.entries()] : []));
      },
      map_keys: (handle) => {
        const m = getHandle(handle);
        return nanboxPointer(allocHandle(m ? [...m.keys()] : []));
      },
      map_values: (handle) => {
        const m = getHandle(handle);
        return nanboxPointer(allocHandle(m ? [...m.values()] : []));
      },

      // ===== Phase 4: Set =====

      set_new: () => nanboxPointer(allocHandle(new Set())),
      set_new_from_array: (arrHandle) => {
        const arr = getHandle(arrHandle) || toJsValue(arrHandle);
        return nanboxPointer(allocHandle(new Set(Array.isArray(arr) ? arr : [])));
      },
      set_add: (handle, value) => {
        const s = getHandle(handle);
        if (s) s.add(toJsValue(value));
      },
      set_has: (handle, value) => {
        const s = getHandle(handle);
        return s?.has(toJsValue(value)) ? 1 : 0;
      },
      set_delete: (handle, value) => {
        const s = getHandle(handle);
        if (s) s.delete(toJsValue(value));
      },
      set_size: (handle) => {
        const s = getHandle(handle);
        return s ? s.size : 0;
      },
      set_clear: (handle) => {
        const s = getHandle(handle);
        if (s) s.clear();
      },
      set_values: (handle) => {
        const s = getHandle(handle);
        return nanboxPointer(allocHandle(s ? [...s.values()] : []));
      },

      // ===== Phase 4: Date =====

      date_new_val: (arg) => {
        const d = isUndefined(arg) ? new Date() : new Date(toJsValue(arg));
        return nanboxPointer(allocHandle(d));
      },
      date_get_time: (handle) => {
        const d = getHandle(handle);
        return d instanceof Date ? d.getTime() : 0;
      },
      date_to_iso_string: (handle) => {
        const d = getHandle(handle);
        if (!(d instanceof Date)) return u64ToF64(TAG_UNDEFINED);
        stringTable.push(d.toISOString());
        return nanboxString(stringTable.length - 1);
      },
      date_get_full_year: (h) => { const d = getHandle(h); return d instanceof Date ? d.getFullYear() : 0; },
      date_get_month: (h) => { const d = getHandle(h); return d instanceof Date ? d.getMonth() : 0; },
      date_get_date: (h) => { const d = getHandle(h); return d instanceof Date ? d.getDate() : 0; },
      date_get_day: (h) => { const d = getHandle(h); return d instanceof Date ? d.getDay() : 0; },
      date_get_hours: (h) => { const d = getHandle(h); return d instanceof Date ? d.getHours() : 0; },
      date_get_minutes: (h) => { const d = getHandle(h); return d instanceof Date ? d.getMinutes() : 0; },
      date_get_seconds: (h) => { const d = getHandle(h); return d instanceof Date ? d.getSeconds() : 0; },
      date_get_milliseconds: (h) => { const d = getHandle(h); return d instanceof Date ? d.getMilliseconds() : 0; },

      // ===== Phase 4: Error =====

      error_new: (msg) => {
        const message = isUndefined(msg) ? undefined : getString(msg);
        return nanboxPointer(allocHandle(new Error(message)));
      },
      error_message: (handle) => {
        const e = getHandle(handle);
        const msg = e instanceof Error ? e.message : '';
        stringTable.push(msg);
        return nanboxString(stringTable.length - 1);
      },

      // ===== Phase 4: RegExp =====

      regexp_new: (pattern, flags) => {
        try {
          const p = getString(pattern);
          const f = getString(flags);
          return nanboxPointer(allocHandle(new RegExp(p, f)));
        } catch (e) {
          if (tryDepth > 0) { currentException = fromJsValue(e); }
          return u64ToF64(TAG_UNDEFINED);
        }
      },
      regexp_test: (regex, str) => {
        const re = getHandle(regex);
        if (!(re instanceof RegExp)) return 0;
        return re.test(getString(str)) ? 1 : 0;
      },

      // ===== Phase 4: Globals =====

      number_coerce: (val) => {
        const v = toJsValue(val);
        return Number(v);
      },
      is_nan: (val) => Number.isNaN(val) ? 1 : 0,
      is_finite: (val) => Number.isFinite(val) ? 1 : 0,

      // ===== Phase 5: Misc =====

      console_log_multi: (argsHandle) => {
        const args = getHandle(argsHandle);
        if (args) console.log(...args.map(toJsValue));
      },

      // ===== Phase 1 Addition: Class inheritance =====

      class_set_parent: (childId, parentId) => {
        const child = getString(childId);
        const parent = getString(parentId);
        classParentTable[child] = parent;
      },

      // ===== Phase 3: Try/Catch =====

      try_start: () => { tryDepth++; },
      try_end: () => { if (tryDepth > 0) tryDepth--; },
      throw_value: (val) => { currentException = val; },
      has_exception: () => currentException !== NO_EXCEPTION ? 1 : 0,
      get_exception: () => {
        const e = currentException;
        currentException = NO_EXCEPTION;
        return e !== NO_EXCEPTION ? e : u64ToF64(TAG_UNDEFINED);
      },

      // ===== Phase 4: URL =====

      url_parse: (urlStr) => {
        try {
          return nanboxPointer(allocHandle(new URL(getString(urlStr))));
        } catch (e) {
          if (tryDepth > 0) { currentException = fromJsValue(e); }
          return u64ToF64(TAG_UNDEFINED);
        }
      },
      url_get_href: (handle) => {
        const u = getHandle(handle);
        if (u instanceof URL) { stringTable.push(u.href); return nanboxString(stringTable.length - 1); }
        return u64ToF64(TAG_UNDEFINED);
      },
      url_get_pathname: (handle) => {
        const u = getHandle(handle);
        if (u instanceof URL) { stringTable.push(u.pathname); return nanboxString(stringTable.length - 1); }
        return u64ToF64(TAG_UNDEFINED);
      },
      url_get_hostname: (handle) => {
        const u = getHandle(handle);
        if (u instanceof URL) { stringTable.push(u.hostname); return nanboxString(stringTable.length - 1); }
        return u64ToF64(TAG_UNDEFINED);
      },
      url_get_port: (handle) => {
        const u = getHandle(handle);
        if (u instanceof URL) { stringTable.push(u.port); return nanboxString(stringTable.length - 1); }
        return u64ToF64(TAG_UNDEFINED);
      },
      url_get_search: (handle) => {
        const u = getHandle(handle);
        if (u instanceof URL) { stringTable.push(u.search); return nanboxString(stringTable.length - 1); }
        return u64ToF64(TAG_UNDEFINED);
      },
      url_get_hash: (handle) => {
        const u = getHandle(handle);
        if (u instanceof URL) { stringTable.push(u.hash); return nanboxString(stringTable.length - 1); }
        return u64ToF64(TAG_UNDEFINED);
      },
      url_get_origin: (handle) => {
        const u = getHandle(handle);
        if (u instanceof URL) { stringTable.push(u.origin); return nanboxString(stringTable.length - 1); }
        return u64ToF64(TAG_UNDEFINED);
      },
      url_get_protocol: (handle) => {
        const u = getHandle(handle);
        if (u instanceof URL) { stringTable.push(u.protocol); return nanboxString(stringTable.length - 1); }
        return u64ToF64(TAG_UNDEFINED);
      },
      url_get_search_params: (handle) => {
        const u = getHandle(handle);
        if (u instanceof URL) return nanboxPointer(allocHandle(u.searchParams));
        return u64ToF64(TAG_UNDEFINED);
      },
      searchparams_get: (handle, key) => {
        const sp = getHandle(handle);
        if (!sp || typeof sp.get !== 'function') return u64ToF64(TAG_NULL);
        const v = sp.get(getString(key));
        if (v === null) return u64ToF64(TAG_NULL);
        stringTable.push(v);
        return nanboxString(stringTable.length - 1);
      },
      searchparams_has: (handle, key) => {
        const sp = getHandle(handle);
        return (sp && typeof sp.has === 'function' && sp.has(getString(key))) ? 1 : 0;
      },
      searchparams_set: (handle, key, val) => {
        const sp = getHandle(handle);
        if (sp && typeof sp.set === 'function') sp.set(getString(key), getString(val));
      },
      searchparams_append: (handle, key, val) => {
        const sp = getHandle(handle);
        if (sp && typeof sp.append === 'function') sp.append(getString(key), getString(val));
      },
      searchparams_delete: (handle, key) => {
        const sp = getHandle(handle);
        if (sp && typeof sp.delete === 'function') sp.delete(getString(key));
      },
      searchparams_to_string: (handle) => {
        const sp = getHandle(handle);
        stringTable.push(sp ? sp.toString() : '');
        return nanboxString(stringTable.length - 1);
      },

      // ===== Phase 4: Crypto =====

      crypto_random_uuid: () => {
        stringTable.push(crypto.randomUUID());
        return nanboxString(stringTable.length - 1);
      },
      crypto_random_bytes: (n) => {
        return nanboxPointer(allocHandle(crypto.getRandomValues(new Uint8Array(n))));
      },

      // ===== Phase 4: Path =====

      path_join: (a, b) => {
        const sa = getString(a), sb = getString(b);
        const joined = (sa + '/' + sb).replace(/\/+/g, '/');
        stringTable.push(joined);
        return nanboxString(stringTable.length - 1);
      },
      path_dirname: (str) => {
        const s = getString(str);
        const idx = s.lastIndexOf('/');
        stringTable.push(idx >= 0 ? (s.substring(0, idx) || '/') : '.');
        return nanboxString(stringTable.length - 1);
      },
      path_basename: (str) => {
        const s = getString(str);
        const idx = s.lastIndexOf('/');
        stringTable.push(idx >= 0 ? s.substring(idx + 1) : s);
        return nanboxString(stringTable.length - 1);
      },
      path_extname: (str) => {
        const s = getString(str);
        const base = s.substring(s.lastIndexOf('/') + 1);
        const idx = base.lastIndexOf('.');
        stringTable.push(idx > 0 ? base.substring(idx) : '');
        return nanboxString(stringTable.length - 1);
      },
      path_resolve: (str) => {
        stringTable.push(getString(str));
        return nanboxString(stringTable.length - 1);
      },

      // ===== Phase 4: Process/OS =====

      os_platform: () => {
        stringTable.push('wasm');
        return nanboxString(stringTable.length - 1);
      },
      process_argv: () => nanboxPointer(allocHandle([])),
      process_cwd: () => {
        stringTable.push('/');
        return nanboxString(stringTable.length - 1);
      },

      // ===== Phase 6: Buffer/Uint8Array =====

      buffer_alloc: (size) => nanboxPointer(allocHandle(new Uint8Array(size))),
      buffer_from_string: (str, encoding) => {
        const s = getString(str);
        return nanboxPointer(allocHandle(new TextEncoder().encode(s)));
      },
      buffer_to_string: (handle, encoding) => {
        const buf = getHandle(handle);
        if (!buf) { stringTable.push(''); return nanboxString(stringTable.length - 1); }
        stringTable.push(new TextDecoder().decode(buf));
        return nanboxString(stringTable.length - 1);
      },
      buffer_get: (handle, idx) => {
        const buf = getHandle(handle);
        return buf ? buf[idx] : 0;
      },
      buffer_set: (handle, idx, val) => {
        const buf = getHandle(handle);
        if (buf) buf[idx] = val;
      },
      buffer_length: (handle) => {
        const buf = getHandle(handle);
        return buf ? buf.length : 0;
      },
      buffer_slice: (handle, start, end) => {
        const buf = getHandle(handle);
        if (!buf) return nanboxPointer(allocHandle(new Uint8Array(0)));
        const e = isUndefined(end) ? undefined : end;
        return nanboxPointer(allocHandle(buf.slice(start, e)));
      },
      buffer_concat: (arrHandle) => {
        const arr = getHandle(arrHandle);
        if (!arr || !Array.isArray(arr)) return nanboxPointer(allocHandle(new Uint8Array(0)));
        const bufs = arr.map(v => {
          const h = typeof v === 'number' ? getHandle(v) : v;
          return h instanceof Uint8Array ? h : new Uint8Array(0);
        });
        const total = bufs.reduce((s, b) => s + b.length, 0);
        const result = new Uint8Array(total);
        let offset = 0;
        bufs.forEach(b => { result.set(b, offset); offset += b.length; });
        return nanboxPointer(allocHandle(result));
      },
      uint8array_new: (size) => nanboxPointer(allocHandle(new Uint8Array(size))),
      uint8array_from: (val) => {
        const v = toJsValue(val);
        return nanboxPointer(allocHandle(Uint8Array.from(Array.isArray(v) ? v : [])));
      },
      uint8array_length: (handle) => {
        const buf = getHandle(handle);
        return buf ? buf.length : 0;
      },
      uint8array_get: (handle, idx) => {
        const buf = getHandle(handle);
        return buf ? buf[idx] : 0;
      },
      uint8array_set: (handle, idx, val) => {
        const buf = getHandle(handle);
        if (buf) buf[idx] = val;
      },

      // ===== Timers =====

      set_timeout: (closureHandle, delay) => {
        const cb = getHandle(closureHandle);
        if (!cb || !wasmInstance) return 0;
        const id = setTimeout(() => {
          const fn = wasmInstance.exports.__indirect_function_table?.get(cb.funcIdx | 0);
          if (fn) fn(...__padBigintArgs(fn, 0, [...cb.captures])); // captures are already BigInt
        }, delay);
        return id;
      },
      set_interval: (closureHandle, delay) => {
        const cb = getHandle(closureHandle);
        if (!cb || !wasmInstance) return 0;
        const id = setInterval(() => {
          const fn = wasmInstance.exports.__indirect_function_table?.get(cb.funcIdx | 0);
          if (fn) fn(...__padBigintArgs(fn, 0, [...cb.captures])); // captures are already BigInt
        }, delay);
        return id;
      },
      clear_timeout: (id) => { clearTimeout(id); },
      clear_interval: (id) => { clearInterval(id); },

      // ===== Response properties =====

      response_status: (handle) => {
        const r = getHandle(handle);
        return (r && typeof r.status === 'number') ? r.status : 0;
      },
      response_ok: (handle) => {
        const r = getHandle(handle);
        return (r && r.ok) ? 1 : 0;
      },
      response_headers_get: (handle, name) => {
        const r = getHandle(handle);
        if (!r || !r.headers) return u64ToF64(TAG_NULL);
        const v = r.headers.get(getString(name));
        if (v === null) return u64ToF64(TAG_NULL);
        stringTable.push(v);
        return nanboxString(stringTable.length - 1);
      },
      response_url: (handle) => {
        const r = getHandle(handle);
        if (!r || typeof r.url !== 'string') return u64ToF64(TAG_UNDEFINED);
        stringTable.push(r.url);
        return nanboxString(stringTable.length - 1);
      },

      // ===== Buffer extras =====

      buffer_copy: (source, target, targetStart, sourceStart, sourceEnd) => {
        const src = getHandle(source);
        const tgt = getHandle(target);
        if (!src || !tgt) return 0;
        const ts = isUndefined(targetStart) ? 0 : targetStart;
        const ss = isUndefined(sourceStart) ? 0 : sourceStart;
        const se = isUndefined(sourceEnd) ? src.length : sourceEnd;
        let copied = 0;
        for (let i = ss; i < se && (ts + copied) < tgt.length; i++) {
          tgt[ts + copied] = src[i];
          copied++;
        }
        return copied;
      },
      buffer_write: (handle, str, offset, encoding) => {
        const buf = getHandle(handle);
        if (!buf) return 0;
        const s = getString(str);
        const encoded = new TextEncoder().encode(s);
        const off = isUndefined(offset) ? 0 : offset;
        let written = 0;
        for (let i = 0; i < encoded.length && (off + i) < buf.length; i++) {
          buf[off + i] = encoded[i];
          written++;
        }
        return written;
      },
      buffer_equals: (handle, other) => {
        const a = getHandle(handle);
        const b = getHandle(other);
        if (!a || !b) return 0;
        if (a.length !== b.length) return 0;
        for (let i = 0; i < a.length; i++) {
          if (a[i] !== b[i]) return 0;
        }
        return 1;
      },
      buffer_is_buffer: (val) => {
        if (!isPointer(val)) return 0;
        const obj = getHandle(val);
        return (obj instanceof Uint8Array || (obj && obj.constructor && obj.constructor.name === 'Buffer')) ? 1 : 0;
      },
      buffer_byte_length: (val) => {
        if (isString(val)) return new TextEncoder().encode(getString(val)).length;
        if (isPointer(val)) {
          const obj = getHandle(val);
          if (obj instanceof Uint8Array) return obj.length;
        }
        return 0;
      },

      // ===== Crypto extras =====

      crypto_sha256: (data) => {
        const str = getString(data);
        const p = (typeof crypto !== 'undefined' && crypto.subtle)
          ? crypto.subtle.digest('SHA-256', new TextEncoder().encode(str))
              .then(buf => { const hex = [...new Uint8Array(buf)].map(b => b.toString(16).padStart(2, '0')).join(''); stringTable.push(hex); return nanboxString(stringTable.length - 1); })
          : Promise.resolve(u64ToF64(TAG_UNDEFINED));
        return nanboxPointer(allocHandle(p));
      },
      crypto_md5: (data) => {
        // MD5 not available in Web Crypto API; return undefined
        // Users should use SHA-256 instead
        return u64ToF64(TAG_UNDEFINED);
      },

      // ===== Path extras =====

      path_is_absolute: (str) => {
        const s = getString(str);
        return (s.startsWith('/') || /^[a-zA-Z]:[\\/]/.test(s)) ? 1 : 0;
      },

      // ===== Phase 5: Async/Promise/Fetch =====

      fetch_url: (urlStr) => {
        const url = getString(urlStr);
        const p = fetch(url);
        return nanboxPointer(allocHandle(p));
      },
      fetch_with_options: (urlStr, methodVal, bodyVal, headersVal, redirectVal) => {
        const url = getString(urlStr);
        const opts = {};
        if (!isUndefined(methodVal)) opts.method = getString(methodVal);
        if (!isUndefined(bodyVal)) opts.body = getString(bodyVal);
        if (isPointer(headersVal)) {
          const h = getHandle(headersVal);
          if (h && typeof h === 'object') opts.headers = h;
        }
        if (!isUndefined(redirectVal)) opts.redirect = getString(redirectVal);
        const p = fetch(url, opts);
        return nanboxPointer(allocHandle(p));
      },
      response_json: (handle) => {
        const resp = getHandle(handle);
        if (!resp || typeof resp.json !== 'function') return u64ToF64(TAG_UNDEFINED);
        const p = resp.json().then(v => fromJsValue(v));
        return nanboxPointer(allocHandle(p));
      },
      response_text: (handle) => {
        const resp = getHandle(handle);
        if (!resp || typeof resp.text !== 'function') return u64ToF64(TAG_UNDEFINED);
        const p = resp.text().then(v => fromJsValue(v));
        return nanboxPointer(allocHandle(p));
      },
      promise_new: () => {
        let resolve;
        const p = new Promise(r => { resolve = r; });
        p.__resolve = resolve;
        return nanboxPointer(allocHandle(p));
      },
      promise_resolve: (handle, value) => {
        const p = getHandle(handle);
        if (p && p.__resolve) p.__resolve(toJsValue(value));
      },
      promise_then: (handle, closureHandle) => {
        const p = getHandle(handle);
        const cb = getHandle(closureHandle);
        if (!p || !(p instanceof Promise)) return handle;
        const newP = p.then(val => {
          if (cb && wasmInstance) {
            const fn = wasmInstance.exports.__indirect_function_table?.get(cb.funcIdx | 0);
            if (fn) return u64ToF64(fn(...__padBigintArgs(fn, 0, [...cb.captures, __jsValueToBits(val)])));
          }
          return fromJsValue(val);
        });
        return nanboxPointer(allocHandle(newP));
      },
      await_promise: (val) => {
        // In synchronous WASM context, we can't truly await.
        // If it's not a promise handle, return as-is.
        // If it IS a promise, return the handle (caller gets a promise handle back).
        // True awaiting happens in JS async functions.
        if (!isPointer(val)) return val;
        const obj = getHandle(val);
        if (obj instanceof Promise) {
          // Can't await synchronously; return the promise handle
          return val;
        }
        return val;
      },

      // Memory-based bridge: ALL bridge function calls go through here.
      // Args are written to WASM memory at 0xFF00 as raw f64, preserving NaN payloads
      // that Firefox would canonicalize if passed as function parameters.
      // nameId = plain f64 string table index, argCount = number of f64 slots written.
      // Returns dummy f64 (0.0). Actual result is written to memory at 0xFF00.
      mem_call: (nameId, argCount, baseAddr) => {
        const name = stringTable[nameId | 0];
        const argc = argCount | 0;
        const base = baseAddr | 0;
        const u64View = new BigUint64Array(wasmMemory.buffer, base, __Math.max(argc, 1));
        const args = [];
        for (let i = 0; i < argc; i++) args.push(__bitsToJsValue(u64View[i]));
        let result;
        const coreFn = __memDispatch[name];
        try {
          if (coreFn) {
            result = coreFn(...args);
          } else {
            const uiFn = __perryUiDispatch[name];
            if (uiFn) {
              result = uiFn(...args);
            } else if (argc > 0) {
              result = __classDispatch(args[0], name, args.slice(1));
            }
          }
        } catch (error) {
          if (tryDepth === 0) throw error;
          currentException = error;
        }
        // Write result back to same base address
        const outU64 = new BigUint64Array(wasmMemory.buffer, base, 1);
        outU64[0] = __jsValueToBits(result);
        return 0;
      },
      mem_call_i32: (nameId, argCount, baseAddr) => {
        const name = stringTable[nameId | 0];
        const argc = argCount | 0;
        const base = baseAddr | 0;
        const u64View = new BigUint64Array(wasmMemory.buffer, base, __Math.max(argc, 1));
        const args = [];
        for (let i = 0; i < argc; i++) args.push(__bitsToJsValue(u64View[i]));
        const fn = __memDispatch[name];
        if (!fn) return 0;
        try {
          return fn(...args) | 0;
        } catch (error) {
          if (tryDepth === 0) throw error;
          currentException = error;
          return 0;
        }
      },

      // Async function implementations (merged from generated code)
      ...(typeof __asyncFuncImpls !== 'undefined' ? __asyncFuncImpls : {}),
    },
    // FFI namespace: external native functions (e.g., bloom_init_window, bloom_draw_rect)
    // Wrapped in Proxy so missing imports are auto-stubbed with no-ops returning
    // NaN-boxed undefined as BigInt, allowing the WASM module to instantiate.
    ffi: new Proxy(typeof __ffiImports !== 'undefined' ? __ffiImports : {}, {
      get(target, prop) {
        if (prop in target) return target[prop];
        return function ffiStub() { return TAG_UNDEFINED; };
      },
    }),
  };
}

// rt-namespace imports whose WASM-declared return type is NOT i64.
// `wrapForI64` MUST NOT BigInt-coerce Number returns for these — the
// WASM caller expects an i32 or f64, and a BigInt return throws
// "Cannot convert a BigInt value to a number" at the import boundary
// (#1049 instances 2/3). Built from the type tables in `emit.rs`:
// every entry with a `t_*_i32` signature plus the f64-return `mem_call`.
const __NON_I64_RETURN_IMPORTS = new Set([
  // i32 return
  'string_eq', 'is_truthy', 'js_strict_eq', 'is_null_or_undefined',
  'object_has_property', 'array_includes', 'array_is_array',
  'string_includes', 'string_startsWith', 'string_endsWith',
  'array_some', 'array_every', 'class_instanceof', 'map_has', 'set_has',
  'regexp_test', 'is_nan', 'is_finite', 'has_exception',
  'searchparams_has', 'response_ok', 'buffer_equals', 'buffer_is_buffer',
  'path_is_absolute',
  // f64 return — dummy 0, real result is in WASM memory
  'mem_call',
  // i32-return memory-bridge
  'mem_call_i32',
  // void return — wrapper passes through `undefined`, but listing here
  // makes the contract explicit and guards against future changes to the
  // wrapper that might try to coerce `0` for a void callee.
  'string_new', 'console_log', 'console_warn', 'console_error',
  'console_log_multi',
  'object_delete', 'object_delete_dynamic',
  'array_unshift', 'array_forEach',
  'try_start', 'try_end', 'throw_value',
  'map_clear', 'map_delete',
  'set_clear', 'set_add', 'set_delete',
  'searchparams_set', 'searchparams_append', 'searchparams_delete',
  'class_set_method', 'class_set_field', 'class_set_static', 'class_set_parent',
  'object_set_dynamic',
  'array_set', 'buffer_set', 'buffer_copy', 'buffer_write',
  'uint8array_set',
  'set_timeout', 'set_interval', 'clear_timeout', 'clear_interval',
  'promise_resolve',
]);

// Wrap a JS function so it interoperates with WASM i64 params/results.
//
// Default wrapping (used for the rt namespace): convert BigInt i64 args to f64
// via bit-reinterpret, so legacy rt.* functions that expect NaN-boxed f64 keep
// working. Number results are coerced back to BigInt for WASM i64 return.
// Necessary because BigInt(NaN) throws. Escape hatch: set `fn.__rawBigint = true`
// on the callee to skip the wrapper entirely and receive raw BigInt bits.
//
// `coerceNumberToBigInt` (default true) is set to false at the wrap site for
// imports whose declared WASM return is `i32`/`f64`/void — see
// `__NON_I64_RETURN_IMPORTS`. Without this guard, #1049 instance 1's
// `BigInt(result)` would mis-encode every i32-return import (is_truthy,
// js_strict_eq, mem_call_i32, …) and the f64-return `mem_call`, throwing
// "Cannot convert a BigInt value to a number" on the very first call
// (instances 2/3 reproduce as soon as `_start` invokes `class_set_method`
// via `mem_call`).
// An import argument's i64 bits as the f64 the runtime reads them as.
function __i64ArgToF64(a) {
  if (typeof a !== 'bigint') return a;
  _u64[0] = a; return _f64[0];
}
function wrapForI64(fn, coerceNumberToBigInt = true) {
  if (fn.__rawBigint === true) return fn;
  // The converted arguments go to `fn` as call arguments, never through an array
  // of numbers: V8 may store such an array as doubles and silence a NaN's payload
  // there, which turned a NaN-boxed string argument into NaN once the page was hot.
  // The arrays for longer calls hold `undefined` first, so they never become doubles.
  // WebAssembly calls an import without a receiver, so `fn` needs none.
  return function(...args) {
    const c = __i64ArgToF64;
    let result;
    switch (args.length) {
      case 0: result = fn(); break;
      case 1: result = fn(c(args[0])); break;
      case 2: result = fn(c(args[0]), c(args[1])); break;
      case 3: result = fn(c(args[0]), c(args[1]), c(args[2])); break;
      case 4: result = fn(c(args[0]), c(args[1]), c(args[2]), c(args[3])); break;
      default: {
        const convertedArgs = new Array(args.length).fill(undefined);
        for (let i = 0; i < args.length; i++) convertedArgs[i] = c(args[i]);
        result = __reflectApply(fn, undefined, convertedArgs);
      }
    }
    if (typeof result === 'bigint') return result;
    if (typeof result === 'number') {
      // #1049 instance 1: this wrapper exists because most callees here are
      // imported from a WASM site declared `i64`. A plain Number return —
      // even a small integer that JS would happily round-trip — throws
      // `TypeError: Cannot convert X to a BigInt` at the import boundary.
      // Coerce integers via `BigInt(n)` and non-integers (NaN-boxed f64
      // payloads) via bit-reinterpret. Skipped for non-i64-return imports
      // (#1049 instances 2/3) — those declare i32/f64 returns and would
      // reject a BigInt with the inverse error.
      if (coerceNumberToBigInt && Number.isInteger(result) && __Math.abs(result) < 2147483648) {
        return BigInt(result);
      }
      if (!coerceNumberToBigInt) return result;
      _f64[0] = result;
      return _u64[0];
    }
    return result;
  };
}

// Wrapper for the ffi namespace: FFI imports are wasm-bindgen-generated functions
// and similar externals that expect PLAIN JS values, not NaN-boxed f64. Decode
// BigInt i64 args (NaN-box bits) to JS values via __bitsToJsValue before calling.
// Fixes Issue #133 items 3/5/6: Firefox/Safari canonicalize foreign NaNs when a
// Number crosses a JS function-call boundary, stripping STRING/POINTER/INT32 tags,
// so bit-reinterpreting BigInt → f64 here would lose the payload. Decoding bypasses
// the f64 round-trip entirely and also gives wasm-bindgen a plain Number for
// INT32-tagged values (avoiding `Cannot convert BigInt value to a number`).
function wrapFfiForI64(fn) {
  if (fn.__rawBigint === true) return fn;
  return function(...args) {
    const convertedArgs = args.map(a => (typeof a === 'bigint') ? __bitsToJsValue(a) : a);
    const result = __reflectApply(fn, this, convertedArgs);
    if (typeof result === 'bigint') return result;
    if (typeof result === 'number') {
      // #1049 instance 1: the WASM import side declares these as `i64`
      // returns (handles, NaN-box bits, etc.). A plain Number return —
      // even a small integer JS could round-trip — throws
      // `TypeError: Cannot convert X to a BigInt` at the import
      // boundary. NaN-box the Number via f64 bit-reinterpret for ALL
      // integers (not just non-integers): a raw `BigInt(1)` round-trips
      // as i64=1 which Perry then mis-reads as f64=5e-324 inside the WASM
      // body (#1049 instance 3 with `add_numbers` returning 7 surfacing
      // as `3.5e-323`). NaN-boxing via __jsValueToBits encodes the value
      // as a proper JSValue so downstream WASM code that reinterprets
      // i64 → f64 sees the original Number.
      return __jsValueToBits(result);
    }
    // Non-numeric result: encode via __jsValueToBits so callers that thread results
    // back into Perry get proper NaN-box bits.
    if (result === undefined) return TAG_UNDEFINED;
    return __jsValueToBits(result);
  };
}

function wrapNamespace(ns, wrapper) {
  return new Proxy(ns, {
    get(target, prop) {
      const v = target[prop];
      if (typeof v === 'function') return wrapper(v);
      return v;
    },
  });
}

// rt-namespace Proxy: pass each import's name into `wrapForI64` so it knows
// whether to BigInt-coerce Number returns. Names listed in
// `__NON_I64_RETURN_IMPORTS` have a non-i64 WASM-declared return (#1049
// instances 2/3) and must pass Numbers through unchanged.
function wrapRtNamespace(ns) {
  return new Proxy(ns, {
    get(target, prop) {
      const v = target[prop];
      if (typeof v === 'function') {
        const coerce = !__NON_I64_RETURN_IMPORTS.has(prop);
        return wrapForI64(v, coerce);
      }
      return v;
    },
  });
}

function wrapImportsForI64(imports) {
  const wrapped = {};
  for (const nsName in imports) {
    if (nsName === 'ffi') {
      wrapped[nsName] = wrapNamespace(imports[nsName], wrapFfiForI64);
    } else {
      wrapped[nsName] = wrapRtNamespace(imports[nsName]);
    }
  }
  return wrapped;
}

// The key of a cell's dead-zone mark: a symbol, which no property of a program's can be.
const __tdz = Symbol('perry.tdz');
function __throwDeadZone(name) {
  throw new ReferenceError(`Cannot access '${name}' before initialization`);
}

// What closure_new makes. Its class, not its keys, tells a closure from a plain
// object that has `funcIdx` / `captures` fields, at no per-closure cost.
class __PerryClosure {
  // A brand, not `instanceof`: an object whose prototype chain reaches a closure is no closure.
  #brand;
  static is(v) {
    return typeof v === 'object' && v !== null && #brand in v;
  }
  // Its function's `__FnInfo`: private, so no program property can change it.
  #info;
  // Non-enumerable, so `for...in` and `Object.keys` see only a closure's own properties.
  constructor(funcIdx, captureCount, info) {
    __defineHidden(this, 'funcIdx', funcIdx);
    __defineHidden(this, 'captures', new Array(captureCount | 0));
    this.#info = info;
  }
  static protoKindOf(closure) {
    return #info in closure ? closure.#info?.protoKind ?? 0 : 0;
  }
  // A closure without a record (none was emitted for its function) keeps `new`.
  static isConstructor(closure) {
    return #info in closure ? closure.#info?.constructible ?? true : false;
  }
  // A closure reads its function's name and length from the record it points at.
  get name() {
    return #info in this ? this.#info?.name : undefined;
  }
  get length() {
    return #info in this ? this.#info?.length : undefined;
  }
}
// A compiled function's own facts. `fn_info` makes a declaration's or closure's once when
// the program starts, and every closure of the function points at it. A class member's is
// made by its registration and held by its class's method table or template, with the
// member's table index.
class __FnInfo {
  constructor(name, length, protoKind, funcIdx, constructible = false) {
    this.name = name;
    this.length = length;
    this.protoKind = protoKind | 0;
    this.funcIdx = funcIdx | 0;
    // `new` may make an instance: not an arrow, a method, or an async or generator function.
    this.constructible = constructible;
    Object.freeze(this);
  }
}
// A function expression whose body reads its own `this`: its body takes the
// receiver of a method call through `closure_this` on entry.
class __PerryReceiverClosure extends __PerryClosure {}
let __closureReceiver;
// One value per function declaration, keyed by its table index (`function_value`).
const __functionValues = new Map();
// One namespace object per source module, keyed by its module index (`module_namespace`).
const __moduleNamespaces = new Map();
function __isPerryClosure(v) {
  return __PerryClosure.is(v);
}
// `receiver.m(...args)` where `m` is a Perry closure. The receiver is cleared
// after the call either way, so no later closure entry can see it.
function __callClosureMethod(closure, receiver, args) {
  if (closure instanceof __PerryReceiverClosure) __closureReceiver = receiver;
  try {
    return __memDispatch.closure_call_spread(closure, args);
  } finally {
    __closureReceiver = undefined;
  }
}
function __typeOf(v) {
  return __isPerryClosure(v) ? 'function' : typeof v;
}

// The prototype a function of each kind has: plain, async, generator, async generator.
const __fnKindProtos = [
  Function.prototype,
  Object.getPrototypeOf(async function () {}),
  Object.getPrototypeOf(function* () {}),
  Object.getPrototypeOf(async function* () {}),
];
// A host function standing for a function of `kind` has that kind's prototype.
function __withKindProto(fn, kind) {
  if (kind) Object.setPrototypeOf(fn, __fnKindProtos[kind]);
  return fn;
}
// A closure's host prototype is its class's; the program sees its kind's.
function __programPrototype(obj, proto) {
  return proto === __PerryClosure.prototype || proto === __PerryReceiverClosure.prototype
    ? __fnKindProtos[__PerryClosure.protoKindOf(obj)]
    : proto;
}

// Class method/static/parent tables. A class's instance methods: name -> the method's
// `__FnInfo` (`class_set_method`, `class_define_computed`).
const classMethodTable = {};
// A class's named and computed instance accessors, and its named static ones: key ->
// { get, set } function table indices, -1 for none (`class_set_accessor`).
const classAccessorTable = Object.create(null);
const classStaticAccessorTable = Object.create(null);
// The resolved keys of a class's computed fields (`__perry_computed_field_key_*`, see
// `lower_class_prop`); its static fields are properties of its class value.
const classStaticTable = {};
// A class's named static methods: name -> the method's `__FnInfo` (`class_set_static_method`).
// Null-prototype, so a method named `__proto__` is an own entry.
const classStaticMethodTable = Object.create(null);
const classParentTable = {};
// A user class's constructor slot (`class_set_parent`, `class_new`), for its class value.
const classCtorSlotTable = Object.create(null);

// Core bridge dispatch table — maps bridge function names to their implementations.
// Args are decoded from NaN-boxed BigInt bits to plain JS values by __bitsToJsValue before dispatch.
// Return values are plain JS values, converted back to BigInt bits by __jsValueToBits in mem_call.
// A user-class instance inherits its class name from one prototype per class, so its
// own keys are only its declared fields (Node's `new Headers(obj)` copies every own
// key). An object literal's shape class has no members to dispatch, so it is a plain
// `{}`. `proto` is a class-expression evaluation's prototype (see __classCtor).
const __classTag = Symbol('perry.class');
function __classOf(obj) { return obj[__classTag]; }
// The class whose instance `obj` is, for `instanceof`: a class prototype holds its
// class's tag as an own key and is an instance of the parent class only.
function __instanceClassOf(obj) {
  return __hasOwn(obj, __classTag)
    ? classParentTable[obj[__classTag]] || null
    : __classOf(obj);
}
// That prototype is also the class value's `prototype`. It inherits from a user parent
// class's prototype, or from the `prototype` a function parent had when the class was
// defined (`class A extends F`), and holds the class's own methods and accessors. A
// declared class with a known constructor slot gets its class value here, so
// `constructor` holds before any read of the class.
function __classProto(className) {
  const t = __classTemplate(className);
  if (t.proto) return t.proto;
  t.proto = Object.create(__classProtoBase(className), { [__classTag]: { value: className } });
  for (const m of Reflect.ownKeys(classMethodTable[className] || {})) {
    __defineHidden(t.proto, m, __classMethodValue(className, m, undefined));
  }
  for (const [key, { get, set }] of Object.entries(classAccessorTable[className] || {})) {
    __defineAccessor(t.proto, key, get, set, undefined);
  }
  if (t.first === undefined && className in classCtorSlotTable) __classRef(className, classCtorSlotTable[className]);
  return t.proto;
}
function __classProtoBase(className) {
  const parent = classParentTable[className];
  return parent && __hasOwn(classCtorSlotTable, parent)
    ? __classProto(parent)
    : __classFunctionParentProto(className);
}
// A compiled accessor as a class definition defines it: a pair's second half joins the
// first. Either table index is -1 for none.
function __defineAccessor(target, key, getIdx, setIdx, evaluation) {
  const prev = Object.getOwnPropertyDescriptor(target, key);
  const { get, set } = Object.getOwnPropertyDescriptor({
    get [key]() { return __classMemberCall(getIdx, evaluation, this, []); },
    set [key](v) { __classMemberCall(setIdx, evaluation, this, [v]); },
  }, key);
  Object.defineProperty(target, key, {
    get: getIdx >= 0 ? get : prev && prev.get,
    set: setIdx >= 0 ? set : prev && prev.set,
    configurable: true,
    enumerable: false,
  });
}
// `class A extends F` with F a function value: F's `prototype` at definition time, which
// may be null.
const __classFunctionParentProtos = new Map();
function __classFunctionParentProto(className) {
  return __classFunctionParentProtos.has(className) ? __classFunctionParentProtos.get(className) : Object.prototype;
}
// A collection constructor's adder (`set` or `add`), as a function that calls it on
// `obj`. It must be callable: a host function or a Perry closure.
function __hostAdder(obj, name) {
  const fn = obj[name];
  if (__isPerryClosure(fn)) {
    return (...args) => {
      __callClosureMethod(fn, obj, args);
      __memDispatch.propagate_exception(true);
    };
  }
  if (typeof fn !== 'function') throw new TypeError(`'${String(fn)}' returned for property '${name}' of object '#<${obj.constructor.name}>' is not a function`);
  return (...args) => __reflectApply(fn, obj, args);
}
// A Map or WeakMap constructor's entries: the adder is read once before the iteration,
// so a subclass override sees them, and an entry is any object whose keys 0 and 1 are
// read as property gets, so a compiled getter runs.
function __addMapEntries(obj, entries) {
  const set = __hostAdder(obj, 'set');
  for (const e of entries) {
    if (Object(e) !== e) throw new TypeError(`Iterator value ${String(e)} is not an entry object`);
    const k = e[0];
    set(k, e[1]);
  }
}
// The class name, after recording its constructor slot the first time `new` sees it.
function __classNoteCtorSlot(className, ctorIdx) {
  const cls = String(className);
  if (ctorIdx !== undefined && !(cls in classCtorSlotTable)) classCtorSlotTable[cls] = ctorIdx | 0;
  return cls;
}
function __classInstance(className, proto) {
  if (className.startsWith('__AnonShape_') || className.startsWith('__PerryDeclaredKeys')) return {};
  return Object.create(proto || __classProto(className));
}

// An object or a function: a class value (see __classRef) is a host function, and
// its static side (`(K as any).key = 1`) is its own properties.
function __holdsProperties(v) {
  return v !== null && (typeof v === 'object' || typeof v === 'function');
}

// The Set/Map `for...of` cursors (see `collection_cursor_next`), by collection and
// then by loop id. Kept beside the collection so a frozen one iterates too.
const __collectionCursors = new WeakMap();
let __collectionCursorSeq = 0;
let __collectionCursorLast = 0;
function __collectionCursorValue(coll, slot) {
  const loops = __collectionCursors.get(coll);
  const cur = loops && loops.get(slot);
  return cur ? cur.value : undefined;
}

// A class used as a value (`const K2 = K`, `{ K }`): one host constructor per class,
// so `new` on it builds what `new K()` builds — an instance (see __classInstance) run
// through the compiled constructor. `ctorIdx` is the constructor's
// table slot, or -1 when the class has none. Its arguments stay Perry values: a
// closure passed to it must reach the compiled constructor as a closure, so
// __constructHostFunction does not wrap them for a constructor in __perryClassCtors.
const __classRefs = new Map();
const __perryClassCtors = new WeakSet();
function __classRef(className, ctorIdx) {
  let ctor = __classRefs.get(className);
  if (!ctor) {
    ctor = __classCtor(className, ctorIdx, undefined);
    __linkClassParent(className, ctor);
    __classRefs.set(className, ctor);
  }
  return ctor;
}

// `class B extends A` with a user class A: B's class value has A's as its
// [[Prototype]], so it inherits A's static side.
function __linkClassParent(className, ctor) {
  const parent = __classParentRef(classParentTable[className]);
  if (parent) Object.setPrototypeOf(ctor, parent);
}

// The class value that stands for `parent`, a class table entry; undefined for a built-in.
function __classParentRef(parent) {
  return parent && __hasOwn(classCtorSlotTable, parent)
    ? __classRef(parent, classCtorSlotTable[parent])
    : undefined;
}
function __isComputedKeySlot(key) {
  return key.startsWith('__perry_computed_field_key_');
}

// Re-parents onto the built-in `base`'s prototype the first prototype up `className`'s
// chain of user classes that inherits from Object.prototype.
function __linkHostBase(className, base) {
  const { prototype } = globalThis[base];
  for (let c = className; c && c !== base; c = classParentTable[c]) {
    const p = __classProto(c);
    const up = Object.getPrototypeOf(p);
    if (up === prototype) break;
    if (up === Object.prototype) {
      Object.setPrototypeOf(p, prototype);
      break;
    }
  }
}

// With `caps`, the constructor is one evaluation of a class expression
// (`Expr::ClassExprFresh`) with that capture environment. Its `prototype` holds
// the class's own members bound to the evaluation, and its instances inherit from it.
// `base` / `init` (an evaluation only; see `builtin_base_init` in emit/expr/classes.rs):
// the built-in parent the instance is made from, and how the implicit constructor
// forwards its args to it, as `new` on a declared class does (class_new_host,
// host_super_init, error_super_init).
function __classCtor(className, ctorIdx, caps, base, init = 0) {
  const evaluated = caps !== undefined;
  const ctor = function (...args) {
    if (new.target === undefined) {
      throw new TypeError(`Class constructor ${className} cannot be invoked without 'new'`);
    }
    const self = typeof base === 'string'
      ? Object.setPrototypeOf(Reflect.construct(globalThis[base], []), proto)
      : __classInstance(className, evaluated ? proto : undefined);
    if (init & 1) __memDispatch.host_super_init(self, args);
    if (init & 2) __memDispatch.error_super_init(self, init & 4 ? args[0] : undefined);
    if (ctorIdx < 0) return self;
    const impl = wasmInstance.exports.__indirect_function_table.get(ctorIdx);
    // The constructor's trailing params are the class's captures (see
    // `synthesize_class_captures`): an evaluation passes its own.
    const envCaps = evaluated ? __evaluationOf(ctor).caps : [];
    args.push(...envCaps);
    const result = __bitsToJsValue(
      __invokeConstructor(impl, envCaps.length, __jsValueToBits(self), ...args.map(__jsValueToBits)));
    // [[Construct]]: only an object result replaces the instance; `return;` yields undefined.
    return result !== null && (typeof result === 'object' || typeof result === 'function') ? result : self;
  };
  Object.defineProperty(ctor, 'name', { value: className });
  Object.defineProperty(ctor, 'length', { value: ctorIdx < 0 ? 0 : __classTemplate(className).ctor?.length ?? 0 });
  // Host `instanceof` walks the class table as class_instanceof does; an instance of
  // an evaluated template answers for its evaluation, as class_instanceof_value does.
  Object.defineProperty(ctor, Symbol.hasInstance, {
    value: (obj) => {
      if (!obj || typeof obj !== 'object') return false;
      if (evaluated && __instanceClassOf(obj) === className) {
        return (__instanceEvaluationOf(obj) || __classTemplate(className).first) === ctor;
      }
      for (let c = __instanceClassOf(obj); c; c = classParentTable[c] || null) {
        if (c === className) return true;
      }
      return false;
    },
  });
  __perryClassCtors.add(ctor);
  if (evaluated) Object.defineProperty(ctor, __evaluationRecord, { value: { template: className, caps } });
  // A declared class's value shares its instances' prototype (see __classProto). An
  // evaluation has its own, holding the class's members bound to it.
  // With a built-in parent, an evaluation's instances are the built-in's objects, whose
  // methods its prototype inherits, directly or through its declared parent classes.
  if (typeof base === 'string') __linkHostBase(classParentTable[className], base);
  const protoBase = evaluated ? __classProtoBase(className) : undefined;
  const proto = evaluated
    ? Object.create(typeof base === 'string' && protoBase === Object.prototype ? globalThis[base].prototype : protoBase)
    : __classProto(className);
  __defineHidden(proto, 'constructor', ctor);
  if (evaluated) {
    for (const m of Object.keys(classMethodTable[className] || {})) {
      __defineHidden(proto, m, __classMethodValue(className, m, ctor));
    }
    // A computed accessor is the one evaluation's that defines it.
    for (const [key, { get, set, computed }] of Object.entries(classAccessorTable[className] || {})) {
      if (!computed) __defineAccessor(proto, key, get, set, ctor);
    }
  }
  // Own named static members only: an inherited one is found along [[Prototype]]
  // (`__linkClassParent`), where a nearer static field shadows it.
  for (const [m, info] of Object.entries(classStaticMethodTable[className] || {})) {
    __defineHidden(ctor, m, evaluated ? __classStaticMethodFn(className, m, info, ctor) : __classStaticMethodValue(className, m));
  }
  for (const [key, { get, set }] of Object.entries(classStaticAccessorTable[className] || {})) {
    __defineAccessor(ctor, key, get, set, evaluated ? ctor : undefined);
  }
  if (evaluated) Object.defineProperties(proto, { [__evaluationTag]: { value: ctor }, [__classTag]: { value: className } });
  Object.defineProperty(ctor, 'prototype', { value: proto, writable: false });
  return ctor;
}

// Class environments (`Expr::ClassEnvGet` and friends). An evaluation is its
// constructor, which owns its record `{template, caps}`. A member reads the captures of
// the evaluation it runs in: the method value's it was called through, else the
// receiver's, else the class's first evaluation (the template's `slots` serve a class
// that never had one). An instance inherits its evaluation from the evaluation's
// prototype rather than holding an own key, which host APIs that copy own keys (Node's
// `new Headers(obj)`) would see.
const __evaluationRecord = Symbol('perry.classEvaluationRecord');
const __evaluationTag = Symbol('perry.classEvaluation');
function __evaluationOf(ctor) {
  return typeof ctor === 'function' ? ctor[__evaluationRecord] : undefined;
}
function __instanceEvaluationOf(obj) {
  return obj !== null && typeof obj === 'object' ? obj[__evaluationTag] : undefined;
}
// The own keys the runtime keeps on a program's functions and classes, which no own-key
// reflection reports.
const __internalSymbols = new Set([__classTag, __evaluationRecord, __evaluationTag]);
function __isInternalKey(obj, key) {
  if (typeof key === 'symbol') {
    return __internalSymbols.has(key) || (key === Symbol.hasInstance && __perryClassCtors.has(obj));
  }
  if (key === 'funcIdx' || key === 'captures') return __isPerryClosure(obj) || __classMethodFns.has(obj);
  return __isComputedKeySlot(key) && __perryClassCtors.has(obj)
    && !__reflectApply(Object.prototype.propertyIsEnumerable, obj, [key]);
}
// A class's template, by name: its first evaluation, capture slots, prototype, fields,
// and its constructor's `__FnInfo` (`class_set_ctor`).
const __classTemplates = new Map();
let __classEnvCall = null;
function __classTemplate(className) {
  let t = __classTemplates.get(className);
  if (!t) __classTemplates.set(className, (t = { first: undefined, slots: [], proto: undefined, fields: new Set(), ctor: undefined }));
  return t;
}
function __classEvaluate(className, ctorIdx, caps, base, init) {
  const ctor = __classCtor(className, ctorIdx, Array.isArray(caps) ? caps : [], base, init);
  __linkClassParent(className, ctor);
  const t = __classTemplate(className);
  if (t.first === undefined) t.first = ctor;
  return ctor;
}
function __classEvaluationOf(receiver, className) {
  const call = __classEnvCall;
  if (call && call.receiver === receiver && __evaluationOf(call.evaluation).template === className) {
    return call.evaluation;
  }
  const own = __instanceEvaluationOf(receiver);
  if (own && __evaluationOf(own).template === className) return own;
  return __classTemplate(className).first;
}
function __classEnvCaps(receiver, className) {
  const ev = __classEvaluationOf(receiver, className);
  return ev ? __evaluationOf(ev).caps : __classTemplate(className).slots;
}

// Class definition evaluation (emit/expr/class_eval.rs). `__classDefining` holds the
// evaluations whose definitions are running, innermost last: a template's computed
// members, key slots and statics go to the evaluation on top while it is the
// template's, else to the class itself.
const __classDefining = [];
let __classStaticThis = null;
function __classDefiningOf(className) {
  const top = __classDefining[__classDefining.length - 1];
  return top !== undefined && __evaluationOf(top).template === className ? top : undefined;
}
function __classDefiningTop() {
  return __classDefining[__classDefining.length - 1];
}
function __defineHidden(target, key, value) {
  Object.defineProperty(target, key, { value, writable: true, configurable: true, enumerable: false });
}
// A named static method as a function value. The compiled method takes no receiver:
// the receiver it is called with is armed for that one method, which takes it on
// entry (`class_static_method_this`), so a direct `C.m()` it makes sees `C`.
// `evaluation`, a class expression's evaluation, supplies its captures.
function __classStaticMethodFn(template, name, info, evaluation) {
  const fn = function (...args) {
    const impl = wasmInstance.exports.__indirect_function_table.get(info.funcIdx);
    const bits = args.map(__jsValueToBits);
    const outerThis = __classStaticThis;
    const outerCall = __classEnvCall;
    if (this !== undefined) __classStaticThis = { template, method: name, value: this, outer: outerThis };
    if (evaluation) __classEnvCall = { receiver: undefined, evaluation };
    try {
      return __bitsToJsValue(__invokeWasmCallback(impl, ...bits));
    } finally {
      __classStaticThis = outerThis;
      __classEnvCall = outerCall;
    }
  };
  Object.defineProperty(fn, 'name', { value: name });
  Object.defineProperty(fn, 'length', { value: info.length });
  __classMethodFns.add(fn);
  return __withKindProto(fn, info.protoKind);
}
// The i64 entry an array bridge calls for `cb`: a Perry closure's compiled function
// after its captures, or a host function with no table entry of its own (a class
// method value, a bound function, or a runtime function such as `path.normalize`)
// called with decoded arguments.
function __arrayCallback(cb) {
  if (typeof cb === 'function' && cb.funcIdx === undefined) {
    return (...bits) => __jsValueToBits(cb(...bits.map(__bitsToJsValue)));
  }
  if (!cb || typeof cb.funcIdx === 'undefined' || !wasmInstance) return undefined;
  const fn = wasmInstance.exports.__indirect_function_table?.get(cb.funcIdx | 0);
  return fn && ((...bits) => __invokeWasmCallback(fn, ...cb.captures, ...bits));
}
// An array callback as a host array method calls it; a value that is not a Perry
// callable is passed on for the host to call or reject.
function __hostPredicate(cb) {
  const call = __arrayCallback(cb);
  return call ? (...args) => __bitsToJsValue(call(...args.map(__jsValueToBits))) : cb;
}
// The one value of a declared class's static method, shared by every class value
// that reaches it, so `Sub.m === Base.m`.
const __classStaticMethodValues = new Map();
function __classStaticMethodValue(cls, name) {
  let byName = __classStaticMethodValues.get(cls);
  if (!byName) __classStaticMethodValues.set(cls, (byName = new Map()));
  let fn = byName.get(name);
  if (!fn) byName.set(name, (fn = __classStaticMethodFn(cls, name, classStaticMethodTable[cls][name], undefined)));
  return fn;
}
// A compiled member called on `self`, in `evaluation`'s capture environment.
function __classMemberCall(funcIdx, evaluation, self, args) {
  const impl = wasmInstance.exports.__indirect_function_table.get(funcIdx);
  const bits = args.map(__jsValueToBits);
  const outer = __classEnvCall;
  if (evaluation) __classEnvCall = { receiver: self, evaluation };
  try {
    return __bitsToJsValue(__invokeWasmCallback(impl, __jsValueToBits(self), ...bits));
  } finally {
    __classEnvCall = outer;
  }
}
// A static block runs with `this` = the evaluation it initializes, in that
// evaluation's capture environment (static code reads it with no receiver).
function __classStaticRun(template, value, funcIdx) {
  const impl = wasmInstance.exports.__indirect_function_table.get(funcIdx);
  const outerThis = __classStaticThis;
  const outerCall = __classEnvCall;
  __classStaticThis = { template, value };
  __classEnvCall = { receiver: undefined, evaluation: value };
  try {
    return __bitsToJsValue(__invokeWasmCallback(impl));
  } finally {
    __classStaticThis = outerThis;
    __classEnvCall = outerCall;
  }
}
// The table entry of a class's accessor, made on first use.
function __classAccessorPair(table, className, key, computed) {
  return ((table[className] ||= Object.create(null))[key] ||= { get: -1, set: -1, computed });
}
// A computed member (`RegisterClassComputedMethod` / `...Accessor`). An instance
// member goes in the template's method table, so every evaluation's instances
// dispatch it; a static one is a property of the class value.
function __classDefineComputed(className, ctorIdx, key, kind, isStatic, a, b, info) {
  const evaluation = __classDefiningOf(className);
  if (isStatic) {
    const target = evaluation || __classRef(className, ctorIdx);
    if (kind === 0) {
      const fn = function (...args) { return __classMemberCall(a, evaluation, this, args); };
      Object.defineProperty(fn, 'name', { value: __methodKeyName(key) });
      Object.defineProperty(fn, 'length', { value: info.length });
      __classMethodFns.add(fn);
      __defineHidden(target, key, __withKindProto(fn, info.protoKind));
      return;
    }
    __defineAccessor(target, key, a, b, evaluation);
    return;
  }
  const methods = (classMethodTable[className] ||= {});
  if (kind === 0) {
    methods[key] = info;
    if (evaluation) __defineHidden(evaluation.prototype, key, __classMethodValue(className, key, evaluation));
    // A prototype made before this member was defined gets it too.
    const proto = __classTemplate(className).proto;
    if (proto) __defineHidden(proto, key, __classMethodValue(className, key, undefined));
    return;
  }
  if (evaluation) __defineAccessor(evaluation.prototype, key, a, b, evaluation);
  __defineAccessor(__classProto(className), key, a, b, undefined);
  if (typeof key === 'string') {
    const pair = __classAccessorPair(classAccessorTable, className, key, true);
    if (a >= 0) pair.get = a;
    if (b >= 0) pair.set = b;
  }
}

// A lowered sync generator drives its resume record, a wasm closure taking
// `(op, arg)` (op 0 next, 1 return, 2 throw), or `(arg)` when it has no catch,
// finally or `yield*`. The record's first five captures are the cells it shares
// with this driver: state, done, sent, executing, and step (how the call ended:
// 0 yield, 1 done, 2 an inner iterator result returned as-is).
const __generatorRecords = new WeakMap();
function __generatorResume(gen, op, arg, method) {
  const entry = __generatorRecords.get(gen);
  if (!entry) throw new TypeError(`Generator.prototype.${method} called on incompatible receiver`);
  const { record, nextOnly } = entry;
  const [state, done, sent, executing, step] = record.captures.slice(0, 5).map(__bitsToJsValue);
  if (executing.value) throw new TypeError("Generator is already executing");
  if (done.value || (op !== 0 && (nextOnly || state.value === 0))) {
    done.value = true;
    if (op === 2) throw arg;
    step.value = 1;
    return { value: op === 1 ? arg : undefined, done: true };
  }
  executing.value = true;
  if (op === 0) sent.value = arg;
  let value;
  try {
    const fn = wasmInstance.exports.__indirect_function_table.get(record.funcIdx | 0);
    const args = (nextOnly ? [arg] : [op, arg]).map(__jsValueToBits);
    value = __bitsToJsValue(__invokeWasmCallback(fn, ...record.captures, ...args));
  } catch (error) {
    done.value = true;
    throw error;
  } finally {
    executing.value = false;
  }
  return step.value === 2 ? value : { value, done: step.value === 1 };
}
const __GeneratorPrototype = Object.create(
  Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]())),
  {
    next: { value(v) { return __generatorResume(this, 0, v, "next"); }, writable: true, configurable: true },
    return: { value(v) { return __generatorResume(this, 1, v, "return"); }, writable: true, configurable: true },
    throw: { value(e) { return __generatorResume(this, 2, e, "throw"); }, writable: true, configurable: true },
    [Symbol.toStringTag]: { value: "Generator", configurable: true },
  },
);

// The `__perry_runtime` iterator-record intrinsics the HIR lowers for...of and array
// destructuring to (perry-hir/src/iterator_record.rs). `iteratorStep` returns `done`
// and leaves the value for the `iteratorStepOutput()` read emitted right after it.
const __ArrayIteratorPrototype = Object.getPrototypeOf([][Symbol.iterator]());
const __intrinsicArrayValues = Array.prototype[Symbol.iterator];
const __intrinsicArrayIteratorNext = __ArrayIteratorPrototype.next;
const __accessorMarker = {};
let __iteratorStepValue;
// The data value `key` resolves to on `obj`'s chain; an accessor is never invoked.
function __lookupData(obj, key) {
  for (let o = obj; o !== null && o !== undefined; o = Object.getPrototypeOf(o)) {
    const d = Object.getOwnPropertyDescriptor(o, key);
    if (d) return "value" in d ? d.value : __accessorMarker;
  }
  return undefined;
}
function __arrayIterationPatched() {
  return __lookupData(Array.prototype, Symbol.iterator) !== __intrinsicArrayValues
    || __lookupData(__ArrayIteratorPrototype, "next") !== __intrinsicArrayIteratorNext;
}
function __isObject(v) {
  return v !== null && (typeof v === "object" || typeof v === "function");
}
function __iteratorClose(iter) {
  const ret = iter.return;
  if (ret === undefined || ret === null) return;
  if (typeof ret !== "function") throw new TypeError(`${String(ret)} is not a function`);
  const result = __reflectApply(ret, iter, []);
  if (!__isObject(result)) throw new TypeError(`Iterator result ${String(result)} is not an object`);
}
function __iteratorStep(iter, next, read) {
  if (typeof next !== "function") throw new TypeError(`${String(next)} is not a function`);
  const result = __reflectApply(next, iter, []);
  if (!__isObject(result)) throw new TypeError(`Iterator result ${String(result)} is not an object`);
  const done = Boolean(result.done);
  __iteratorStepValue = !done && read !== false ? result.value : undefined;
  return done;
}
function __iterableToArray(v) {
  if (Array.isArray(v)) return v;
  if (v !== null && v !== undefined && typeof v[Symbol.iterator] === "function") return Array.from(v);
  const out = [];
  if (__isObject(v)) {
    const next = v.next;
    while (!__iteratorStep(v, next, true)) out.push(__iteratorStepValue);
  }
  return out;
}

// A tagged template's strings array per call site, keyed by the HIR site id's halves.
const __taggedTemplates = new Map();
// Perry's own identity for a well-known symbol the host's `Symbol` lacks.
const __missingWellKnownSymbols = Object.create(null);

// `node:path` for the web target: `posix` with `posix.win32`, as Node.js v26.12.1
// has them. The path functions are lib/path.js from Node.js, with primordials
// spelled as method calls; `matchGlob` is Perry's own. The browser has no
// working directory, so `resolve` and `relative` resolve against what this
// runtime's `process.cwd()` answers, and win32 sees that directory as `\`.
//
// lib/path.js carries this notice:
//
// Copyright Joyent, Inc. and other Node contributors.
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the
// "Software"), to deal in the Software without restriction, including
// without limitation the rights to use, copy, modify, merge, publish,
// distribute, sublicense, and/or sell copies of the Software, and to permit
// persons to whom the Software is furnished to do so, subject to the
// following conditions:
//
// The above copyright notice and this permission notice shall be included
// in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
// OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
// MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
// NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
// DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
// USE OR OTHER DEALINGS IN THE SOFTWARE.
const __nodePath = (() => {
  const CHAR_UPPERCASE_A = 65, CHAR_LOWERCASE_A = 97, CHAR_UPPERCASE_Z = 90,
    CHAR_LOWERCASE_Z = 122, CHAR_DOT = 46, CHAR_FORWARD_SLASH = 47,
    CHAR_BACKWARD_SLASH = 92, CHAR_COLON = 58, CHAR_QUESTION_MARK = 63;
  const cwd = () => __memDispatch.process_cwd();
  // Node's ERR_INVALID_ARG_TYPE message, for the value kinds a path argument can be.
  function invalidArgType(name, expected, value) {
    let received;
    if (value == null) {
      received = ` Received ${value}`;
    } else if (typeof value === 'function') {
      received = ` Received function ${value.name}`;
    } else if (typeof value === 'object') {
      received = value.constructor?.name ?
        ` Received an instance of ${value.constructor.name}` : ' Received [Object: null prototype]';
    } else {
      let shown = typeof value === 'bigint' ? `${value}n` : String(value);
      if (shown.length > 28) shown = `${shown.slice(0, 25)}...`;
      if (typeof value === 'string') shown = `'${shown}'`;
      received = ` Received type ${typeof value} (${shown})`;
    }
    const error = new TypeError(`The "${name}" argument must be of type ${expected}.${received}`);
    error.code = 'ERR_INVALID_ARG_TYPE';
    return error;
  }
  function validateString(value, name) {
    if (typeof value !== 'string') throw invalidArgType(name, 'string', value);
  }
  function validateObject(value, name) {
    if (value === null || typeof value !== 'object' || Array.isArray(value)) throw invalidArgType(name, 'object', value);
  }
function isPathSeparator(code) {
    return code === CHAR_FORWARD_SLASH || code === CHAR_BACKWARD_SLASH;
  }
  function isPosixPathSeparator(code) {
    return code === CHAR_FORWARD_SLASH;
  }
  const WINDOWS_RESERVED_NAMES = [
    'CON', 'PRN', 'AUX', 'NUL',
    'COM1', 'COM2', 'COM3', 'COM4', 'COM5', 'COM6', 'COM7', 'COM8', 'COM9',
    'LPT1', 'LPT2', 'LPT3', 'LPT4', 'LPT5', 'LPT6', 'LPT7', 'LPT8', 'LPT9',
    'COM\xb9', 'COM\xb2', 'COM\xb3',
    'LPT\xb9', 'LPT\xb2', 'LPT\xb3',
  ];
  function isWindowsReservedName(path, colonIndex) {
    const devicePart = (path.slice(0, colonIndex)).toUpperCase();
    return WINDOWS_RESERVED_NAMES.includes(devicePart);
  }
  function isWindowsDeviceRoot(code) {
    return (code >= CHAR_UPPERCASE_A && code <= CHAR_UPPERCASE_Z) ||
           (code >= CHAR_LOWERCASE_A && code <= CHAR_LOWERCASE_Z);
  }
  function normalizeString(path, allowAboveRoot, separator, isPathSeparator) {
    let res = '';
    let lastSegmentLength = 0;
    let lastSlash = -1;
    let dots = 0;
    let code = 0;
    for (let i = 0; i <= path.length; ++i) {
      if (i < path.length)
        code = path.charCodeAt(i);
      else if (isPathSeparator(code))
        break;
      else
        code = CHAR_FORWARD_SLASH;
      if (isPathSeparator(code)) {
        if (lastSlash === i - 1 || dots === 1) {
        } else if (dots === 2) {
          if (res.length < 2 || lastSegmentLength !== 2 ||
              res.charCodeAt(res.length - 1) !== CHAR_DOT ||
              res.charCodeAt(res.length - 2) !== CHAR_DOT) {
            if (res.length > 2) {
              const lastSlashIndex = res.length - lastSegmentLength - 1;
              if (lastSlashIndex === -1) {
                res = '';
                lastSegmentLength = 0;
              } else {
                res = res.slice(0, lastSlashIndex);
                lastSegmentLength =
                  res.length - 1 - res.lastIndexOf(separator);
              }
              lastSlash = i;
              dots = 0;
              continue;
            } else if (res.length !== 0) {
              res = '';
              lastSegmentLength = 0;
              lastSlash = i;
              dots = 0;
              continue;
            }
          }
          if (allowAboveRoot) {
            res += res.length > 0 ? `${separator}..` : '..';
            lastSegmentLength = 2;
          }
        } else {
          if (res.length > 0)
            res += `${separator}${path.slice(lastSlash + 1, i)}`;
          else
            res = path.slice(lastSlash + 1, i);
          lastSegmentLength = i - lastSlash - 1;
        }
        lastSlash = i;
        dots = 0;
      } else if (code === CHAR_DOT && dots !== -1) {
        ++dots;
      } else {
        dots = -1;
      }
    }
    return res;
  }
  function formatExt(ext) {
    return ext ? `${ext[0] === '.' ? '' : '.'}${ext}` : '';
  }
  function _format(sep, pathObject) {
    validateObject(pathObject, 'pathObject');
    const dir = pathObject.dir || pathObject.root;
    const base = pathObject.base ||
      `${pathObject.name || ''}${formatExt(pathObject.ext)}`;
    if (!dir) {
      return base;
    }
    return dir === pathObject.root ? `${dir}${base}` : `${dir}${sep}${base}`;
  }
  const forwardSlashRegExp = /\//g;
  const win32 = {
    resolve(...args) {
      let resolvedDevice = '';
      let resolvedTail = '';
      let resolvedAbsolute = false;
      for (let i = args.length - 1; i >= -1; i--) {
        let path;
        if (i >= 0) {
          path = args[i];
          validateString(path, `paths[${i}]`);
          if (path.length === 0) {
            continue;
          }
        } else if (resolvedDevice.length === 0) {
          path = cwd();
          if (args.length === 0 || ((args.length === 1 && (args[0] === '' || args[0] === '.')) &&
              isPathSeparator(path.charCodeAt(0)))) {
            return path.replace(forwardSlashRegExp, '\\');
          }
        } else {
          path = cwd();
          if (path === undefined ||
              ((path.slice(0, 2)).toLowerCase() !==
              resolvedDevice.toLowerCase() &&
              path.charCodeAt(2) === CHAR_BACKWARD_SLASH)) {
            path = `${resolvedDevice}\\`;
          }
        }
        const len = path.length;
        let rootEnd = 0;
        let device = '';
        let isAbsolute = false;
        const code = path.charCodeAt(0);
        if (len === 1) {
          if (isPathSeparator(code)) {
            rootEnd = 1;
            isAbsolute = true;
          }
        } else if (isPathSeparator(code)) {
          isAbsolute = true;
          if (isPathSeparator(path.charCodeAt(1))) {
            let j = 2;
            let last = j;
            while (j < len &&
                   !isPathSeparator(path.charCodeAt(j))) {
              j++;
            }
            if (j < len && j !== last) {
              const firstPart = path.slice(last, j);
              last = j;
              while (j < len &&
                     isPathSeparator(path.charCodeAt(j))) {
                j++;
              }
              if (j < len && j !== last) {
                last = j;
                while (j < len &&
                       !isPathSeparator(path.charCodeAt(j))) {
                  j++;
                }
                if (j === len || j !== last) {
                  if (firstPart !== '.' && firstPart !== '?') {
                    device =
                      `\\\\${firstPart}\\${path.slice(last, j)}`;
                    rootEnd = j;
                  } else {
                    device = `\\\\${firstPart}`;
                    rootEnd = 4;
                  }
                }
              }
            }
          } else {
            rootEnd = 1;
          }
        } else if (isWindowsDeviceRoot(code) &&
                    path.charCodeAt(1) === CHAR_COLON) {
          device = path.slice(0, 2);
          rootEnd = 2;
          if (len > 2 && isPathSeparator(path.charCodeAt(2))) {
            isAbsolute = true;
            rootEnd = 3;
          }
        }
        if (device.length > 0) {
          if (resolvedDevice.length > 0) {
            if (device.toLowerCase() !==
                resolvedDevice.toLowerCase())
              continue;
          } else {
            resolvedDevice = device;
          }
        }
        if (resolvedAbsolute) {
          if (resolvedDevice.length > 0)
            break;
        } else {
          resolvedTail =
            `${path.slice(rootEnd)}\\${resolvedTail}`;
          resolvedAbsolute = isAbsolute;
          if (isAbsolute && resolvedDevice.length > 0) {
            break;
          }
        }
      }
      resolvedTail = normalizeString(resolvedTail, !resolvedAbsolute, '\\',
                                     isPathSeparator);
      return resolvedAbsolute ?
        `${resolvedDevice}\\${resolvedTail}` :
        `${resolvedDevice}${resolvedTail}` || '.';
    },
    normalize(path) {
      validateString(path, 'path');
      const len = path.length;
      if (len === 0)
        return '.';
      let rootEnd = 0;
      let device;
      let isAbsolute = false;
      const code = path.charCodeAt(0);
      if (len === 1) {
        return isPosixPathSeparator(code) ? '\\' : path;
      }
      if (isPathSeparator(code)) {
        isAbsolute = true;
        if (isPathSeparator(path.charCodeAt(1))) {
          let j = 2;
          let last = j;
          while (j < len &&
                 !isPathSeparator(path.charCodeAt(j))) {
            j++;
          }
          if (j < len && j !== last) {
            const firstPart = path.slice(last, j);
            last = j;
            while (j < len &&
                   isPathSeparator(path.charCodeAt(j))) {
              j++;
            }
            if (j < len && j !== last) {
              last = j;
              while (j < len &&
                     !isPathSeparator(path.charCodeAt(j))) {
                j++;
              }
              if (j === len || j !== last) {
                if (firstPart === '.' || firstPart === '?') {
                  device = `\\\\${firstPart}`;
                  rootEnd = 4;
                  const colonIndex = path.indexOf(':');
                  const possibleDevice = path.slice(4, colonIndex + 1);
                  if (isWindowsReservedName(possibleDevice, possibleDevice.length - 1)) {
                    device = `\\\\?\\${possibleDevice}`;
                    rootEnd = 4 + possibleDevice.length;
                  }
                } else if (j === len) {
                  return `\\\\${firstPart}\\${path.slice(last)}\\`;
                } else {
                  device =
                    `\\\\${firstPart}\\${path.slice(last, j)}`;
                  rootEnd = j;
                }
              }
            }
          }
        } else {
          rootEnd = 1;
        }
      } else {
        const colonIndex = path.indexOf(':');
        if (colonIndex > 0) {
          if (isWindowsDeviceRoot(code) && colonIndex === 1) {
            device = path.slice(0, 2);
            rootEnd = 2;
            if (len > 2 && isPathSeparator(path.charCodeAt(2))) {
              isAbsolute = true;
              rootEnd = 3;
            }
          } else if (isWindowsReservedName(path, colonIndex)) {
            device = path.slice(0, colonIndex + 1);
            rootEnd = colonIndex + 1;
          }
        }
      }
      let tail = rootEnd < len ?
        normalizeString(path.slice(rootEnd),
                        !isAbsolute, '\\', isPathSeparator) :
        '';
      if (tail.length === 0 && !isAbsolute)
        tail = '.';
      if (tail.length > 0 &&
          isPathSeparator(path.charCodeAt(len - 1)))
        tail += '\\';
      if (!isAbsolute && device === undefined && path.includes(':')) {
        if (tail.length >= 2 &&
            isWindowsDeviceRoot(tail.charCodeAt(0)) &&
            tail.charCodeAt(1) === CHAR_COLON) {
          return `.\\${tail}`;
        }
        let index = path.indexOf(':');
        do {
          if (index === len - 1 || isPathSeparator(path.charCodeAt(index + 1))) {
            return `.\\${tail}`;
          }
        } while ((index = path.indexOf(':', index + 1)) !== -1);
      }
      const colonIndex = path.indexOf(':');
      if (isWindowsReservedName(path, colonIndex)) {
        return `.\\${device ?? ''}${tail}`;
      }
      if (device === undefined) {
        return isAbsolute ? `\\${tail}` : tail;
      }
      return isAbsolute ? `${device}\\${tail}` : `${device}${tail}`;
    },
    isAbsolute(path) {
      validateString(path, 'path');
      const len = path.length;
      if (len === 0)
        return false;
      const code = path.charCodeAt(0);
      return isPathSeparator(code) ||
        (len > 2 &&
        isWindowsDeviceRoot(code) &&
        path.charCodeAt(1) === CHAR_COLON &&
        isPathSeparator(path.charCodeAt(2)));
    },
    join(...args) {
      if (args.length === 0)
        return '.';
      const path = [];
      for (let i = 0; i < args.length; ++i) {
        const arg = args[i];
        validateString(arg, 'path');
        if (arg.length > 0) {
          path.push(arg);
        }
      }
      if (path.length === 0)
        return '.';
      const firstPart = path[0];
      let joined = path.join('\\');
      let needsReplace = true;
      let slashCount = 0;
      if (isPathSeparator(firstPart.charCodeAt(0))) {
        ++slashCount;
        const firstLen = firstPart.length;
        if (firstLen > 1 &&
            isPathSeparator(firstPart.charCodeAt(1))) {
          ++slashCount;
          if (firstLen > 2) {
            if (isPathSeparator(firstPart.charCodeAt(2)))
              ++slashCount;
            else {
              needsReplace = false;
            }
          }
        }
      }
      if (needsReplace) {
        while (slashCount < joined.length &&
               isPathSeparator(joined.charCodeAt(slashCount))) {
          slashCount++;
        }
        if (slashCount >= 2)
          joined = `\\${joined.slice(slashCount)}`;
      }
      const parts = [];
      let part = '';
      for (let i = 0; i < joined.length; i++) {
        if (joined[i] === '\\') {
          if (part) parts.push(part);
          part = '';
          while (i + 1 < joined.length && joined[i + 1] === '\\') i++;
        } else {
          part += joined[i];
        }
      }
      if (part) parts.push(part);
      if (parts.some((p) => {
        const colonIndex = p.indexOf(':');
        return colonIndex !== -1 && isWindowsReservedName(p, colonIndex);
      })) {
        let result = '';
        for (let i = 0; i < joined.length; i++) {
          result += joined[i] === '/' ? '\\' : joined[i];
        }
        return result;
      }
      return win32.normalize(joined);
    },
    relative(from, to) {
      validateString(from, 'from');
      validateString(to, 'to');
      if (from === to)
        return '';
      const fromOrig = win32.resolve(from);
      const toOrig = win32.resolve(to);
      if (fromOrig === toOrig)
        return '';
      from = fromOrig.toLowerCase();
      to = toOrig.toLowerCase();
      if (from === to)
        return '';
      if (fromOrig.length !== from.length || toOrig.length !== to.length) {
        const fromSplit = fromOrig.split('\\');
        const toSplit = toOrig.split('\\');
        if (fromSplit[fromSplit.length - 1] === '') {
          fromSplit.pop();
        }
        if (toSplit[toSplit.length - 1] === '') {
          toSplit.pop();
        }
        const fromLen = fromSplit.length;
        const toLen = toSplit.length;
        const length = fromLen < toLen ? fromLen : toLen;
        let i;
        for (i = 0; i < length; i++) {
          if (fromSplit[i].toLowerCase() !== toSplit[i].toLowerCase()) {
            break;
          }
        }
        if (i === 0) {
          return toOrig;
        } else if (i === length) {
          if (toLen > length) {
            return (toSplit.slice(i)).join('\\');
          }
          if (fromLen > length) {
            return ('..\\').repeat(fromLen - 1 - i) + '..';
          }
          return '';
        }
        return ('..\\').repeat(fromLen - i) + (toSplit.slice(i)).join('\\');
      }
      let fromStart = 0;
      while (fromStart < from.length &&
             from.charCodeAt(fromStart) === CHAR_BACKWARD_SLASH) {
        fromStart++;
      }
      let fromEnd = from.length;
      while (
        fromEnd - 1 > fromStart &&
        from.charCodeAt(fromEnd - 1) === CHAR_BACKWARD_SLASH
      ) {
        fromEnd--;
      }
      const fromLen = fromEnd - fromStart;
      let toStart = 0;
      while (toStart < to.length &&
             to.charCodeAt(toStart) === CHAR_BACKWARD_SLASH) {
        toStart++;
      }
      let toEnd = to.length;
      while (toEnd - 1 > toStart &&
             to.charCodeAt(toEnd - 1) === CHAR_BACKWARD_SLASH) {
        toEnd--;
      }
      const toLen = toEnd - toStart;
      const length = fromLen < toLen ? fromLen : toLen;
      let lastCommonSep = -1;
      let i = 0;
      for (; i < length; i++) {
        const fromCode = from.charCodeAt(fromStart + i);
        if (fromCode !== to.charCodeAt(toStart + i))
          break;
        else if (fromCode === CHAR_BACKWARD_SLASH)
          lastCommonSep = i;
      }
      if (i !== length) {
        if (lastCommonSep === -1)
          return toOrig;
      } else {
        if (toLen > length) {
          if (to.charCodeAt(toStart + i) ===
              CHAR_BACKWARD_SLASH) {
            return toOrig.slice(toStart + i + 1);
          }
          if (i === 2) {
            return toOrig.slice(toStart + i);
          }
        }
        if (fromLen > length) {
          if (from.charCodeAt(fromStart + i) ===
              CHAR_BACKWARD_SLASH) {
            lastCommonSep = i;
          } else if (i === 2) {
            lastCommonSep = 3;
          }
        }
        if (lastCommonSep === -1)
          lastCommonSep = 0;
      }
      let out = '';
      for (i = fromStart + lastCommonSep + 1; i <= fromEnd; ++i) {
        if (i === fromEnd ||
            from.charCodeAt(i) === CHAR_BACKWARD_SLASH) {
          out += out.length === 0 ? '..' : '\\..';
        }
      }
      toStart += lastCommonSep;
      if (out.length > 0)
        return `${out}${toOrig.slice(toStart, toEnd)}`;
      if (toOrig.charCodeAt(toStart) === CHAR_BACKWARD_SLASH)
        ++toStart;
      return toOrig.slice(toStart, toEnd);
    },
    toNamespacedPath(path) {
      if (typeof path !== 'string' || path.length === 0)
        return path;
      const resolvedPath = win32.resolve(path);
      if (resolvedPath.length <= 2)
        return path;
      if (resolvedPath.charCodeAt(0) === CHAR_BACKWARD_SLASH) {
        if (resolvedPath.charCodeAt(1) === CHAR_BACKWARD_SLASH) {
          const code = resolvedPath.charCodeAt(2);
          if (code !== CHAR_QUESTION_MARK && code !== CHAR_DOT) {
            return `\\\\?\\UNC\\${resolvedPath.slice(2)}`;
          }
        }
      } else if (
        isWindowsDeviceRoot(resolvedPath.charCodeAt(0)) &&
        resolvedPath.charCodeAt(1) === CHAR_COLON &&
        resolvedPath.charCodeAt(2) === CHAR_BACKWARD_SLASH
      ) {
        return `\\\\?\\${resolvedPath}`;
      }
      return resolvedPath;
    },
    dirname(path) {
      validateString(path, 'path');
      const len = path.length;
      if (len === 0)
        return '.';
      let rootEnd = -1;
      let offset = 0;
      const code = path.charCodeAt(0);
      if (len === 1) {
        return isPathSeparator(code) ? path : '.';
      }
      if (isPathSeparator(code)) {
        rootEnd = offset = 1;
        if (isPathSeparator(path.charCodeAt(1))) {
          let j = 2;
          let last = j;
          while (j < len &&
                 !isPathSeparator(path.charCodeAt(j))) {
            j++;
          }
          if (j < len && j !== last) {
            last = j;
            while (j < len &&
                   isPathSeparator(path.charCodeAt(j))) {
              j++;
            }
            if (j < len && j !== last) {
              last = j;
              while (j < len &&
                     !isPathSeparator(path.charCodeAt(j))) {
                j++;
              }
              if (j === len) {
                return path;
              }
              if (j !== last) {
                rootEnd = offset = j + 1;
              }
            }
          }
        }
      } else if (isWindowsDeviceRoot(code) &&
                 path.charCodeAt(1) === CHAR_COLON) {
        rootEnd =
          len > 2 && isPathSeparator(path.charCodeAt(2)) ? 3 : 2;
        offset = rootEnd;
      }
      let end = -1;
      let matchedSlash = true;
      for (let i = len - 1; i >= offset; --i) {
        if (isPathSeparator(path.charCodeAt(i))) {
          if (!matchedSlash) {
            end = i;
            break;
          }
        } else {
          matchedSlash = false;
        }
      }
      if (end === -1) {
        if (rootEnd === -1)
          return '.';
        end = rootEnd;
      }
      return path.slice(0, end);
    },
    basename(path, suffix) {
      if (suffix !== undefined)
        validateString(suffix, 'suffix');
      validateString(path, 'path');
      let start = 0;
      let end = -1;
      let matchedSlash = true;
      if (path.length >= 2 &&
          isWindowsDeviceRoot(path.charCodeAt(0)) &&
          path.charCodeAt(1) === CHAR_COLON) {
        start = 2;
      }
      if (suffix !== undefined && suffix.length > 0 && suffix.length <= path.length) {
        if (suffix === path)
          return '';
        let extIdx = suffix.length - 1;
        let firstNonSlashEnd = -1;
        for (let i = path.length - 1; i >= start; --i) {
          const code = path.charCodeAt(i);
          if (isPathSeparator(code)) {
            if (!matchedSlash) {
              start = i + 1;
              break;
            }
          } else {
            if (firstNonSlashEnd === -1) {
              matchedSlash = false;
              firstNonSlashEnd = i + 1;
            }
            if (extIdx >= 0) {
              if (code === suffix.charCodeAt(extIdx)) {
                if (--extIdx === -1) {
                  end = i;
                }
              } else {
                extIdx = -1;
                end = firstNonSlashEnd;
              }
            }
          }
        }
        if (start === end)
          end = firstNonSlashEnd;
        else if (end === -1)
          end = path.length;
        return path.slice(start, end);
      }
      for (let i = path.length - 1; i >= start; --i) {
        if (isPathSeparator(path.charCodeAt(i))) {
          if (!matchedSlash) {
            start = i + 1;
            break;
          }
        } else if (end === -1) {
          matchedSlash = false;
          end = i + 1;
        }
      }
      if (end === -1)
        return '';
      return path.slice(start, end);
    },
    extname(path) {
      validateString(path, 'path');
      let start = 0;
      let startDot = -1;
      let startPart = 0;
      let end = -1;
      let matchedSlash = true;
      let preDotState = 0;
      if (path.length >= 2 &&
          path.charCodeAt(1) === CHAR_COLON &&
          isWindowsDeviceRoot(path.charCodeAt(0))) {
        start = startPart = 2;
      }
      for (let i = path.length - 1; i >= start; --i) {
        const code = path.charCodeAt(i);
        if (isPathSeparator(code)) {
          if (!matchedSlash) {
            startPart = i + 1;
            break;
          }
          continue;
        }
        if (end === -1) {
          matchedSlash = false;
          end = i + 1;
        }
        if (code === CHAR_DOT) {
          if (startDot === -1)
            startDot = i;
          else if (preDotState !== 1)
            preDotState = 1;
        } else if (startDot !== -1) {
          preDotState = -1;
        }
      }
      if (startDot === -1 ||
          end === -1 ||
          preDotState === 0 ||
          (preDotState === 1 &&
           startDot === end - 1 &&
           startDot === startPart + 1)) {
        return '';
      }
      return path.slice(startDot, end);
    },
    format: _format.bind(null, '\\'),
    parse(path) {
      validateString(path, 'path');
      const ret = { root: '', dir: '', base: '', ext: '', name: '' };
      if (path.length === 0)
        return ret;
      const len = path.length;
      let rootEnd = 0;
      let code = path.charCodeAt(0);
      if (len === 1) {
        if (isPathSeparator(code)) {
          ret.root = ret.dir = path;
          return ret;
        }
        ret.base = ret.name = path;
        return ret;
      }
      if (isPathSeparator(code)) {
        rootEnd = 1;
        if (isPathSeparator(path.charCodeAt(1))) {
          let j = 2;
          let last = j;
          while (j < len &&
                 !isPathSeparator(path.charCodeAt(j))) {
            j++;
          }
          if (j < len && j !== last) {
            last = j;
            while (j < len &&
                   isPathSeparator(path.charCodeAt(j))) {
              j++;
            }
            if (j < len && j !== last) {
              last = j;
              while (j < len &&
                     !isPathSeparator(path.charCodeAt(j))) {
                j++;
              }
              if (j === len) {
                rootEnd = j;
              } else if (j !== last) {
                rootEnd = j + 1;
              }
            }
          }
        }
      } else if (isWindowsDeviceRoot(code) &&
                 path.charCodeAt(1) === CHAR_COLON) {
        if (len <= 2) {
          ret.root = ret.dir = path;
          return ret;
        }
        rootEnd = 2;
        if (isPathSeparator(path.charCodeAt(2))) {
          if (len === 3) {
            ret.root = ret.dir = path;
            return ret;
          }
          rootEnd = 3;
        }
      }
      if (rootEnd > 0)
        ret.root = path.slice(0, rootEnd);
      let startDot = -1;
      let startPart = rootEnd;
      let end = -1;
      let matchedSlash = true;
      let i = path.length - 1;
      let preDotState = 0;
      for (; i >= rootEnd; --i) {
        code = path.charCodeAt(i);
        if (isPathSeparator(code)) {
          if (!matchedSlash) {
            startPart = i + 1;
            break;
          }
          continue;
        }
        if (end === -1) {
          matchedSlash = false;
          end = i + 1;
        }
        if (code === CHAR_DOT) {
          if (startDot === -1)
            startDot = i;
          else if (preDotState !== 1)
            preDotState = 1;
        } else if (startDot !== -1) {
          preDotState = -1;
        }
      }
      if (end !== -1) {
        if (startDot === -1 ||
            preDotState === 0 ||
            (preDotState === 1 &&
             startDot === end - 1 &&
             startDot === startPart + 1)) {
          ret.base = ret.name = path.slice(startPart, end);
        } else {
          ret.name = path.slice(startPart, startDot);
          ret.base = path.slice(startPart, end);
          ret.ext = path.slice(startDot, end);
        }
      }
      if (startPart > 0 && startPart !== rootEnd)
        ret.dir = path.slice(0, startPart - 1);
      else
        ret.dir = ret.root;
      return ret;
    },
    matchesGlob(path, pattern) {
      return matchGlob(path, pattern, true);
    },
    sep: '\\',
    delimiter: ';',
    win32: null,
    posix: null,
  };
  const posixCwd = cwd;
  const posix = {
    resolve(...args) {
      if (args.length === 0 || (args.length === 1 && (args[0] === '' || args[0] === '.'))) {
        const cwd = posixCwd();
        if (cwd.charCodeAt(0) === CHAR_FORWARD_SLASH) {
          return cwd;
        }
      }
      let resolvedPath = '';
      let resolvedAbsolute = false;
      for (let i = args.length - 1; i >= 0 && !resolvedAbsolute; i--) {
        const path = args[i];
        validateString(path, `paths[${i}]`);
        if (path.length === 0) {
          continue;
        }
        resolvedPath = `${path}/${resolvedPath}`;
        resolvedAbsolute = path[0] === '/';
      }
      if (!resolvedAbsolute) {
        const cwd = posixCwd();
        resolvedPath = `${cwd}/${resolvedPath}`;
        resolvedAbsolute =
          cwd.charCodeAt(0) === CHAR_FORWARD_SLASH;
      }
      resolvedPath = normalizeString(resolvedPath, !resolvedAbsolute, '/',
                                     isPosixPathSeparator);
      if (resolvedAbsolute) {
        return `/${resolvedPath}`;
      }
      return resolvedPath.length > 0 ? resolvedPath : '.';
    },
    normalize(path) {
      validateString(path, 'path');
      if (path.length === 0)
        return '.';
      const isAbsolute = path[0] === '/';
      const trailingSeparator = path[path.length - 1] === '/';
      path = normalizeString(path, !isAbsolute, '/', isPosixPathSeparator);
      if (path.length === 0) {
        if (isAbsolute)
          return '/';
        return trailingSeparator ? './' : '.';
      }
      if (trailingSeparator)
        path += '/';
      return isAbsolute ? `/${path}` : path;
    },
    isAbsolute(path) {
      validateString(path, 'path');
      return path.length > 0 &&
             path.charCodeAt(0) === CHAR_FORWARD_SLASH;
    },
    join(...args) {
      if (args.length === 0)
        return '.';
      const path = [];
      for (let i = 0; i < args.length; ++i) {
        const arg = args[i];
        validateString(arg, 'path');
        if (arg.length > 0) {
          path.push(arg);
        }
      }
      if (path.length === 0)
        return '.';
      return posix.normalize(path.join('/'));
    },
    relative(from, to) {
      validateString(from, 'from');
      validateString(to, 'to');
      if (from === to)
        return '';
      from = posix.resolve(from);
      to = posix.resolve(to);
      if (from === to)
        return '';
      const fromStart = 1;
      const fromEnd = from.length;
      const fromLen = fromEnd - fromStart;
      const toStart = 1;
      const toLen = to.length - toStart;
      const length = (fromLen < toLen ? fromLen : toLen);
      let lastCommonSep = -1;
      let i = 0;
      for (; i < length; i++) {
        const fromCode = from.charCodeAt(fromStart + i);
        if (fromCode !== to.charCodeAt(toStart + i))
          break;
        else if (fromCode === CHAR_FORWARD_SLASH)
          lastCommonSep = i;
      }
      if (i === length) {
        if (toLen > length) {
          if (to.charCodeAt(toStart + i) === CHAR_FORWARD_SLASH) {
            return to.slice(toStart + i + 1);
          }
          if (i === 0) {
            return to.slice(toStart + i);
          }
        } else if (fromLen > length) {
          if (from.charCodeAt(fromStart + i) ===
              CHAR_FORWARD_SLASH) {
            lastCommonSep = i;
          } else if (i === 0) {
            lastCommonSep = 0;
          }
        }
      }
      let out = '';
      for (i = fromStart + lastCommonSep + 1; i <= fromEnd; ++i) {
        if (i === fromEnd ||
            from.charCodeAt(i) === CHAR_FORWARD_SLASH) {
          out += out.length === 0 ? '..' : '/..';
        }
      }
      return `${out}${to.slice(toStart + lastCommonSep)}`;
    },
    toNamespacedPath(path) {
      return path;
    },
    dirname(path) {
      validateString(path, 'path');
      if (path.length === 0)
        return '.';
      const hasRoot = path.charCodeAt(0) === CHAR_FORWARD_SLASH;
      let end = -1;
      let matchedSlash = true;
      for (let i = path.length - 1; i >= 1; --i) {
        if (path.charCodeAt(i) === CHAR_FORWARD_SLASH) {
          if (!matchedSlash) {
            end = i;
            break;
          }
        } else {
          matchedSlash = false;
        }
      }
      if (end === -1)
        return hasRoot ? '/' : '.';
      if (hasRoot && end === 1)
        return '//';
      return path.slice(0, end);
    },
    basename(path, suffix) {
      if (suffix !== undefined)
        validateString(suffix, 'suffix');
      validateString(path, 'path');
      let start = 0;
      let end = -1;
      let matchedSlash = true;
      if (suffix !== undefined && suffix.length > 0 && suffix.length <= path.length) {
        if (suffix === path)
          return '';
        let extIdx = suffix.length - 1;
        let firstNonSlashEnd = -1;
        for (let i = path.length - 1; i >= 0; --i) {
          const code = path.charCodeAt(i);
          if (code === CHAR_FORWARD_SLASH) {
            if (!matchedSlash) {
              start = i + 1;
              break;
            }
          } else {
            if (firstNonSlashEnd === -1) {
              matchedSlash = false;
              firstNonSlashEnd = i + 1;
            }
            if (extIdx >= 0) {
              if (code === suffix.charCodeAt(extIdx)) {
                if (--extIdx === -1) {
                  end = i;
                }
              } else {
                extIdx = -1;
                end = firstNonSlashEnd;
              }
            }
          }
        }
        if (start === end)
          end = firstNonSlashEnd;
        else if (end === -1)
          end = path.length;
        return path.slice(start, end);
      }
      for (let i = path.length - 1; i >= 0; --i) {
        if (path.charCodeAt(i) === CHAR_FORWARD_SLASH) {
          if (!matchedSlash) {
            start = i + 1;
            break;
          }
        } else if (end === -1) {
          matchedSlash = false;
          end = i + 1;
        }
      }
      if (end === -1)
        return '';
      return path.slice(start, end);
    },
    extname(path) {
      validateString(path, 'path');
      let startDot = -1;
      let startPart = 0;
      let end = -1;
      let matchedSlash = true;
      let preDotState = 0;
      for (let i = path.length - 1; i >= 0; --i) {
        const char = path[i];
        if (char === '/') {
          if (!matchedSlash) {
            startPart = i + 1;
            break;
          }
          continue;
        }
        if (end === -1) {
          matchedSlash = false;
          end = i + 1;
        }
        if (char === '.') {
          if (startDot === -1)
            startDot = i;
          else if (preDotState !== 1)
            preDotState = 1;
        } else if (startDot !== -1) {
          preDotState = -1;
        }
      }
      if (startDot === -1 ||
          end === -1 ||
          preDotState === 0 ||
          (preDotState === 1 &&
           startDot === end - 1 &&
           startDot === startPart + 1)) {
        return '';
      }
      return path.slice(startDot, end);
    },
    format: _format.bind(null, '/'),
    parse(path) {
      validateString(path, 'path');
      const ret = { root: '', dir: '', base: '', ext: '', name: '' };
      if (path.length === 0)
        return ret;
      const isAbsolute =
        path.charCodeAt(0) === CHAR_FORWARD_SLASH;
      let start;
      if (isAbsolute) {
        ret.root = '/';
        start = 1;
      } else {
        start = 0;
      }
      let startDot = -1;
      let startPart = 0;
      let end = -1;
      let matchedSlash = true;
      let i = path.length - 1;
      let preDotState = 0;
      for (; i >= start; --i) {
        const char = path[i];
        if (char === '/') {
          if (!matchedSlash) {
            startPart = i + 1;
            break;
          }
          continue;
        }
        if (end === -1) {
          matchedSlash = false;
          end = i + 1;
        }
        if (char === '.') {
          if (startDot === -1)
            startDot = i;
          else if (preDotState !== 1)
            preDotState = 1;
        } else if (startDot !== -1) {
          preDotState = -1;
        }
      }
      if (end !== -1) {
        const start = startPart === 0 && isAbsolute ? 1 : startPart;
        if (startDot === -1 ||
            preDotState === 0 ||
            (preDotState === 1 &&
            startDot === end - 1 &&
            startDot === startPart + 1)) {
          ret.base = ret.name = path.slice(start, end);
        } else {
          ret.name = path.slice(start, startDot);
          ret.base = path.slice(start, end);
          ret.ext = path.slice(startDot, end);
        }
      }
      if (startPart > 0)
        ret.dir = path.slice(0, startPart - 1);
      else if (isAbsolute)
        ret.dir = '/';
      return ret;
    },
    matchesGlob(path, pattern) {
      return matchGlob(path, pattern, false);
    },
    sep: '/',
    delimiter: ':',
    win32: null,
    posix: null,
  };
  posix.win32 = win32.win32 = win32;
  posix.posix = win32.posix = posix;
  win32._makeLong = win32.toNamespacedPath;
  posix._makeLong = posix.toNamespacedPath;
  // `matchesGlob`: minimatch 10 as lib/internal/fs/glob.js configures it (nonegate,
  // nocomment, windowsPathsNoEscape, optimizationLevel 2), case-sensitive. Brace
  // expansion follows brace-expansion; segments compile as minimatch's AST does.
  const GLOBSTAR = {};
  const ESC_OPEN = '\0o', ESC_CLOSE = '\0c';
  function balancedBraces(str) {
    let ai = str.indexOf('{'), bi = str.indexOf('}', ai + 1), i = ai;
    let left = str.length, right, result;
    if (ai < 0 || bi <= 0) return null;
    const begs = [];
    while (i >= 0 && !result) {
      if (i === ai) {
        begs.push(i);
        ai = str.indexOf('{', i + 1);
      } else if (begs.length === 1) {
        result = [begs.pop(), bi];
      } else {
        const beg = begs.pop();
        if (beg < left) { left = beg; right = bi; }
        bi = str.indexOf('}', i + 1);
      }
      i = ai < bi && ai >= 0 ? ai : bi;
    }
    if (begs.length && right !== undefined) result = [left, right];
    return result && { pre: str.slice(0, result[0]), body: str.slice(result[0] + 1, result[1]),
      post: str.slice(result[1] + 1) };
  }
  function commaParts(str) {
    if (!str) return [''];
    const m = balancedBraces(str);
    if (!m) return str.split(',');
    const p = m.pre.split(',');
    p[p.length - 1] += `{${m.body}}`;
    const post = commaParts(m.post);
    if (m.post.length) {
      p[p.length - 1] += post.shift();
      p.push(...post);
    }
    return p;
  }
  // brace-expansion's limits: at most 100000 expansions, 4000000 characters in all.
  const EXPANSION_MAX = 1e5, EXPANSION_MAX_LENGTH = 4e6;
  function braceSequence(body, alpha) {
    const n = body.split('..');
    const num = (s) => isNaN(s) ? s.charCodeAt(0) : parseInt(s, 10);
    const x = num(n[0]), y = num(n[1]), width = Math.max(n[0].length, n[1].length);
    let step = n.length === 3 ? Math.max(Math.abs(num(n[2])), 1) : 1;
    if (y < x) step = -step;
    const pad = n.some((s) => /^-?0\d/.test(s));
    const out = [];
    let length = 0;
    for (let i = x; (step > 0 ? i <= y : i >= y) && out.length < EXPANSION_MAX; i += step) {
      let c = alpha ? String.fromCharCode(i) : String(i);
      if (alpha && c === '\\') c = '';
      if (!alpha && pad && width > c.length) {
        const z = '0'.repeat(width - c.length);
        c = i < 0 ? `-${z}${c.slice(1)}` : z + c;
      }
      if (length + c.length > EXPANSION_MAX_LENGTH) break;
      out.push(c);
      length += c.length;
    }
    return out;
  }
  function combine(acc, pre, values, dropEmpties) {
    const out = [];
    let length = 0;
    for (const a of acc) {
      for (const v of values) {
        if (out.length >= EXPANSION_MAX) return out;
        const expansion = a + pre + v;
        if (dropEmpties && !expansion) continue;
        if (length + expansion.length > EXPANSION_MAX_LENGTH) return out;
        out.push(expansion);
        length += expansion.length;
      }
    }
    return out;
  }
  function expandBraces(str, isTop) {
    let acc = [''], dropEmpties = false, firstGroup = true;
    for (;;) {
      const m = balancedBraces(str);
      if (!m) return combine(acc, str, [''], dropEmpties);
      const { pre, body, post } = m;
      if (pre.endsWith('$')) {
        acc = combine(acc, `${pre}{${body}}`, [''], dropEmpties && !post.length);
        firstGroup = false;
        if (!post.length) break;
        str = post;
        continue;
      }
      const numeric = /^-?\d+\.\.-?\d+(?:\.\.-?\d+)?$/.test(body);
      const alpha = /^[a-zA-Z]\.\.[a-zA-Z](?:\.\.-?\d+)?$/.test(body);
      if (!numeric && !alpha && !body.includes(',')) {
        if (/,(?!,).*\}/.test(post)) {
          str = `${pre}{${body}${ESC_CLOSE}${post}`;
          isTop = true;
          continue;
        }
        return combine(acc, `${pre}{${body}}${post}`, [''], dropEmpties);
      }
      if (firstGroup) {
        dropEmpties = isTop && !numeric && !alpha;
        firstGroup = false;
      }
      let values;
      if (numeric || alpha) {
        values = braceSequence(body, alpha);
      } else {
        let n = commaParts(body);
        if (n.length === 1) {
          n = expandBraces(n[0], false).map((s) => `{${s}}`);
          if (n.length === 1) {
            acc = combine(acc, pre + n[0], [''], dropEmpties && !post.length);
            if (!post.length) break;
            str = post;
            continue;
          }
        }
        const dropsEmpties = dropEmpties && !post.length && !pre && !acc.some((a) => a);
        values = [];
        let length = 0;
        outer: for (const part of n) {
          for (const v of expandBraces(part, false)) {
            if (dropsEmpties && !v) continue;
            if (values.length >= EXPANSION_MAX || length + v.length > EXPANSION_MAX_LENGTH) break outer;
            values.push(v);
            length += v.length;
          }
        }
      }
      acc = combine(acc, pre, values, dropEmpties && !post.length);
      if (!post.length) break;
      str = post;
    }
    return acc;
  }
  const POSIX_CLASSES = {
    '[:alnum:]': ['\\p{L}\\p{Nl}\\p{Nd}', true], '[:alpha:]': ['\\p{L}\\p{Nl}', true],
    '[:ascii:]': ['\\x00-\\x7f', false], '[:blank:]': ['\\p{Zs}\\t', true],
    '[:cntrl:]': ['\\p{Cc}', true], '[:digit:]': ['\\p{Nd}', true],
    '[:graph:]': ['\\p{Z}\\p{C}', true, true], '[:lower:]': ['\\p{Ll}', true],
    '[:print:]': ['\\p{C}', true], '[:punct:]': ['\\p{P}', true],
    '[:space:]': ['\\p{Z}\\t\\r\\n\\v\\f', true], '[:upper:]': ['\\p{Lu}', true],
    '[:word:]': ['\\p{L}\\p{Nl}\\p{Nd}\\p{Pc}', true], '[:xdigit:]': ['A-Fa-f0-9', false],
  };
  const escapeRe = (s) => s.replace(/[-[\]{}()*+?.,\\^$|#\s]/g, '\\$&');
  // A `[...]` class at `pos`: [source, literal or null, length consumed, needs the u flag].
  function globClass(glob, pos) {
    const ranges = [], negs = [], esc = (s) => s.replace(/[[\]\\-]/g, '\\$&');
    let i = pos + 1, sawStart = false, u = false, negate = false, endPos = pos, rangeStart = '';
    scan: while (i < glob.length) {
      const c = glob[i];
      if ((c === '!' || c === '^') && i === pos + 1) {
        negate = true;
        i++;
        continue;
      }
      if (c === ']' && sawStart) {
        endPos = i + 1;
        break;
      }
      sawStart = true;
      if (c === '[') {
        for (const cls in POSIX_CLASSES) {
          if (glob.startsWith(cls, i)) {
            if (rangeStart) return ['$.', null, glob.length - pos, false];
            const [source, unicode, negated] = POSIX_CLASSES[cls];
            i += cls.length;
            (negated ? negs : ranges).push(source);
            u ||= unicode;
            continue scan;
          }
        }
      }
      if (rangeStart) {
        if (c > rangeStart) ranges.push(`${esc(rangeStart)}-${esc(c)}`);
        else if (c === rangeStart) ranges.push(esc(c));
        rangeStart = '';
        i++;
      } else if (glob.startsWith('-]', i + 1)) {
        ranges.push(esc(c + '-'));
        i += 2;
      } else if (glob.startsWith('-', i + 1)) {
        rangeStart = c;
        i += 2;
      } else {
        ranges.push(esc(c));
        i++;
      }
    }
    if (endPos < i) return null;
    if (!ranges.length && !negs.length) return ['$.', null, glob.length - pos, false];
    if (!negs.length && ranges.length === 1 && /^\\?.$/.test(ranges[0]) && !negate) {
      const r = ranges[0].slice(-1);
      return [escapeRe(r), r, endPos - pos, false];
    }
    const sranges = `[${negate ? '^' : ''}${ranges.join('')}]`;
    const snegs = `[${negate ? '' : '^'}${negs.join('')}]`;
    const source = ranges.length && negs.length ? `(${sranges}|${snegs})` : ranges.length ? sranges : snegs;
    return [source, null, endPos - pos, u];
  }
  // minimatch's guard at the start of a segment: a wildcard does not match a leading
  // `.`, and a pattern starting with `.` and a wildcard does not match `.` or `..`.
  function startGuard(src) {
    if ((src.startsWith('\\.') && '[.'.includes(src[2] || '-')) ||
        (src.startsWith('\\.\\.') && '[.'.includes(src[4] || '-'))) return '(?!\\.\\.?$)';
    return '[.'.includes(src[0] || '-') ? '(?!\\.)' : '';
  }
  const isExtglob = (segment, i) => '@+*?!'.includes(segment[i]) && segment[i + 1] === '(';
  // minimatch parses extglobs three levels deep, and deeper only where the outer type can
  // adopt the inner one (its adoptionAnyMap), which costs no level.
  const EXTGLOB_ADOPTS = { '!': '?@', '?': '?@', '@': '?@', '*': '*+?@', '+': '+@?*' };
  const extglobDepth = (type, depth, c) => {
    const adopts = type !== null && EXTGLOB_ADOPTS[type].includes(c);
    return depth <= 2 || adopts ? (adopts ? depth : depth + 1) : -1;
  };
  // The arms of the extglob whose `(` is at `open`, as minimatch's parser finds them: a
  // `|` or `)` inside a `[...]` class or a nested extglob does not end an arm, and a bare
  // `(` is a literal. `null` when the group is not closed.
  function extglobArms(segment, open, depth, type) {
    const arms = [];
    let start = open + 1, inClass = false, classStart = -1, classNeg = false;
    for (let i = open + 1; i < segment.length;) {
      const c = segment[i++];
      if (inClass) {
        if (i === classStart + 1) {
          if (c === '^' || c === '!') classNeg = true;
        } else if (c === ']' && !(i === classStart + 2 && classNeg)) {
          inClass = false;
        }
        continue;
      }
      if (c === '[') {
        inClass = true;
        classStart = i;
        classNeg = false;
      } else if (isExtglob(segment, i - 1) && extglobDepth(type, depth, c) >= 0) {
        const inner = extglobArms(segment, i, extglobDepth(type, depth, c), c);
        if (!inner) return null;
        i = inner.close + 1;
      } else if (c === '|' || c === ')') {
        arms.push(segment.slice(start, i - 1));
        start = i;
        if (c === ')') return { arms, close: i - 1 };
      }
    }
    return null;
  }
  // A segment pattern as { src, literal (when it has no magic), u }. `tail` is the source
  // of what follows this pattern up to the end of the segment, which a negative extglob
  // inside it must also exclude (minimatch's fillNegs).
  function globSource(segment, atStart, tail = '', depth = 0, type = null) {
    let src = '', literal = '', magic = false, u = false, inOpenClass = false;
    const noEmpty = atStart && /^\*+$/.test(segment);
    for (let i = 0; i < segment.length; i++) {
      const c = segment[i];
      const inner = !inOpenClass && isExtglob(segment, i) ? extglobDepth(type, depth, c) : -1;
      const group = inner >= 0 ? extglobArms(segment, i + 1, inner, c) : null;
      // A whole-segment extglob with an empty body is the literal text (`@()`).
      const emptyWhole = group && type === null && i === 0 && group.close === segment.length - 1 &&
        c !== '!' && group.arms.every((a) => a === '');
      if (group && !emptyWhole) {
        const j = group.close;
        const rest = segment.slice(j + 1);
        // Only a negative extglob reads the continuation; building it for every group
        // would compile the rest of the segment once per group.
        const needsTail = c === '!' || group.arms.some((a) => a.includes('!('));
        const restTail = needsTail ? globSource(rest, false, tail, depth, type).src + tail : '';
        const guarded = atStart && i === 0;
        const parts = group.arms.map((a) => globSource(a, false, c === '!' ? '' : restTail, inner, c));
        u ||= parts.some((p) => p.u);
        const open = parts.map((p) => p.src).join('|');
        const first = guarded ? parts.map((p) => startGuard(p.src) + p.src).join('|') : open;
        if (c === '!') {
          src += `(?:(?!(?:${open})${restTail}$)${guarded ? '(?!\\.)' : ''}[^/]*?)`;
        } else if ((c === '+' || c === '*') && first !== open) {
          src += `(?:(?:${first})(?:${open})*?)${c === '*' ? '?' : ''}`;
        } else {
          src += `(?:${first})${c === '@' ? '' : c}`;
        }
        magic = true;
        i = j;
        continue;
      }
      if (c === '*') {
        while (segment[i + 1] === '*') i++;
        src += noEmpty ? '[^/]+?' : '[^/]*?';
        magic = true;
      } else if (c === '?') {
        src += '[^/]';
        magic = true;
      } else if (c === '[' && globClass(segment, i)) {
        const [classSrc, classLiteral, consumed, unicode] = globClass(segment, i);
        src += classSrc;
        literal += classLiteral ?? '';
        magic ||= classLiteral === null;
        u ||= unicode;
        i += consumed - 1;
      } else if (c === '[') {
        // An unclosed class: a literal `[`, and no extglob after it in this segment.
        src += escapeRe(c);
        literal += c;
        inOpenClass = true;
      } else {
        src += escapeRe(c);
        literal += c;
      }
    }
    if (atStart && !(/^[@+*?!]\(/.test(segment)) && segment !== '.' && segment !== '..') {
      src = startGuard(src) + src;
    }
    return { src, literal: magic ? null : literal, u };
  }
  // minimatch's optimizationLevel 2 on a split path or pattern, in place: drop `.` and
  // empty inner segments and fold `x/..`. Answers whether anything changed.
  function foldSegments(parts, win, isPattern) {
    let changed = false;
    for (let again = true; again;) {
      again = false;
      for (let i = 1; i < parts.length - 1; i++) {
        if (i === 1 && parts[1] === '' && parts[0] === '') continue;
        if (parts[i] === '.' || parts[i] === '') {
          parts.splice(i--, 1);
          again = true;
        }
      }
      if (parts[0] === '.' && parts.length === 2 && (parts[1] === '.' || parts[1] === '')) {
        parts.pop();
        again = true;
      }
      for (let dd = 1; dd < parts.length; dd++) {
        const p = parts[dd - 1];
        if (parts[dd] === '..' && p && p !== '.' && p !== '..' && p !== '**' &&
            (isPattern || !(win && /^[a-z]:$/i.test(p)))) {
          parts.splice(dd - 1, 2, ...(isPattern && dd === 1 && parts[dd + 1] === '**' ? ['.'] : []));
          again = true;
          break;
        }
      }
      changed ||= again;
    }
    if (parts.length === 0) parts.push('');
    return changed;
  }
  // minimatch's first preprocessing phase: collapse `**/**`, and split `**/../a/b`
  // into `../a/b` and `**/a/b`.
  function preprocess(patterns, win) {
    const named = (s) => s && s !== '.' && s !== '..';
    for (let changed = true; changed;) {
      changed = false;
      for (const parts of patterns) {
        for (let gs = parts.indexOf('**'); gs !== -1; gs = parts.indexOf('**', gs + 1)) {
          let gss = gs;
          while (parts[gss + 1] === '**') gss++;
          if (gss > gs) parts.splice(gs + 1, gss - gs);
          if (parts[gs + 1] !== '..' || !named(parts[gs + 2]) || !named(parts[gs + 3])) continue;
          changed = true;
          parts.splice(gs, 1);
          const other = parts.slice();
          other[gs] = '**';
          patterns.push(other);
          gs--;
        }
        changed = foldSegments(parts, win, true) || changed;
      }
    }
    return patterns;
  }
  const hidden = (segment) => segment !== undefined && segment[0] === '.';
  function matchSegments(file, pattern, fi) {
    let pi = 0;
    for (; fi < file.length && pi < pattern.length; fi++, pi++) {
      const p = pattern[pi];
      if (typeof p === 'string' ? file[fi] !== p : !p.test(file[fi])) return false;
    }
    if (pi < pattern.length) return false;
    return fi === file.length || (fi === file.length - 1 && file[fi] === '');
  }
  // minimatch's globstar walk: a head before the first `**`, a tail after the last,
  // and the sections between them placed left to right.
  function matchParts(file, pattern) {
    const first = pattern.indexOf(GLOBSTAR);
    if (first === -1) return matchSegments(file, pattern, 0);
    const last = pattern.lastIndexOf(GLOBSTAR);
    const head = pattern.slice(0, first), tail = pattern.slice(last + 1);
    let fi = head.length;
    if (fi && !matchSegments(file.slice(0, fi), head, 0)) return false;
    let tailMatch = 0;
    if (tail.length) {
      if (tail.length + fi > file.length) return false;
      if (matchSegments(file, tail, file.length - tail.length)) {
        tailMatch = tail.length;
      } else {
        if (file[file.length - 1] !== '' || fi + tail.length === file.length ||
            !matchSegments(file, tail, file.length - tail.length - 1)) return false;
        tailMatch = tail.length + 1;
      }
    }
    const sections = [[]];
    for (const p of pattern.slice(first + 1, last)) {
      if (p === GLOBSTAR) sections.push([]);
      else sections[sections.length - 1].push(p);
    }
    const end = file.length - tailMatch;
    if (first === last) {
      for (let i = fi; i < end; i++) if (hidden(file[i])) return false;
      return tailMatch > 0 || fi < end;
    }
    let after = end;
    for (const section of sections) after -= section.length;
    const bounds = sections.map((section) => (after += section.length) - section.length);
    return !!matchSections(file, sections, bounds, fi, 0, tailMatch > 0);
  }
  function matchSections(file, sections, bounds, fi, si, sawTail) {
    const body = sections[si];
    if (!body) {
      for (; fi < file.length; fi++) {
        sawTail = true;
        if (hidden(file[fi])) return false;
      }
      return sawTail;
    }
    for (; fi <= bounds[si]; fi++) {
      if (matchSegments(file.slice(0, fi + body.length), body, fi) && si < 200) {
        const sub = matchSections(file, sections, bounds, fi + body.length, si + 1, sawTail);
        if (sub !== false) return sub;
      }
      if (hidden(file[fi])) return false;
    }
    return null;
  }
  // Literal `{` / `}` and NUL around brace expansion: NUL is escaped first, so a marker
  // can never be confused with the pattern's own text.
  const ESC_NUL = '\0z';
  const unescapeBraces = (s) => s.replace(/\0([zoc])/g, (_, k) => k === 'z' ? '\0' : k === 'o' ? '{' : '}');
  function matchGlob(path, pattern, win) {
    validateString(path, 'path');
    validateString(pattern, 'pattern');
    if (pattern.length > 65536) throw new TypeError('pattern is too long');
    if (pattern === '') return path === '';
    const split = (p) => win && /^\/\/[^/]+/.test(p) ? ['', ...p.split(/\/+/)] : p.split(/\/+/);
    const drive = (s) => win && typeof s === 'string' && /^[a-z]:$/i.test(s);
    // minimatch folds the split path in place while matching the first pattern, so a
    // later pattern sees (and aligns its drive root against) the folded path.
    const file = split(win ? path.replace(/\\/g, '/') : path);
    const slashed = pattern.replace(/\\/g, '/');
    let expanded = [slashed];
    if (/\{(?:(?!\{).)*\}/.test(slashed)) {
      const escaped = slashed.replace(/\0/g, ESC_NUL);
      expanded = expandBraces(escaped.startsWith('{}') ? ESC_OPEN + ESC_CLOSE + escaped.slice(2) : escaped, true)
        .map(unescapeBraces);
    }
    for (const parts of preprocess([...new Set(expanded)].map(split), win)) {
      const compiled = parts.map((s) => {
        if (s === '**') return GLOBSTAR;
        const { src, literal, u } = globSource(s, true);
        return literal ?? new RegExp(`^${src}$`, u ? 'u' : '');
      });
      // win32 roots: `//?/C:` is the drive `C:`, and drives compare without case.
      let fileStart = 0, patternStart = 0;
      if (win) {
        if (parts[0] === '' && parts[1] === '' && parts[2] === '?' && drive(compiled[3])) compiled[2] = '?';
        const unc = (p) => p[0] === '' && p[1] === '' && p[2] === '?' && drive(p[3]);
        const fdi = drive(file[0]) ? 0 : unc(file) ? 3 : -1;
        const pdi = drive(compiled[0]) ? 0 : unc(compiled) ? 3 : -1;
        if (fdi >= 0 && pdi >= 0 && file[fdi].toLowerCase() === compiled[pdi].toLowerCase()) {
          compiled[pdi] = file[fdi];
          fileStart = fdi;
          patternStart = pdi;
        }
      }
      foldSegments(file, win, false);
      if (matchParts(file.slice(fileStart), compiled.slice(patternStart))) return true;
    }
    return false;
  }
  return posix;
})();

// An ES module namespace over a CommonJS module object: its keys plus `default`, sorted,
// on a null prototype, tagged `Module`, not extensible, and refusing writes, redefinitions
// and deletions of its exports as a module namespace object does.
function __esmNamespace(module) {
  const ns = Object.create(null);
  for (const key of [...Object.keys(module), 'default'].sort()) {
    const value = key === 'default' ? module : module[key];
    Object.defineProperty(ns, key, { value, writable: true, enumerable: true, configurable: false });
  }
  Object.defineProperty(ns, Symbol.toStringTag, { value: 'Module' });
  Object.preventExtensions(ns);
  return new Proxy(ns, {
    set: () => false,
    defineProperty: () => false,
    deleteProperty: (target, key) => !Object.hasOwn(target, key),
    setPrototypeOf: (target, proto) => proto === null,
  });
}
const __nodePathNamespaces = { posix: undefined, win32: undefined };

// The bridge tables have no prototype: mem_call indexes them by a call site's method name,
// and `o.isPrototypeOf(x)` must fall through to __classDispatch, not find Object.prototype's.
// The receivers the array bridges walk (`indexOf`, `map`, `join`, ...): an array or a
// typed array, whose own method then runs with the typed array's semantics.
const __arrayOrTyped = (v) => Array.isArray(v) || (ArrayBuffer.isView(v) && !(v instanceof DataView));

const __memDispatch = {
  __proto__: null,
  // `()` asks only whether array iteration is patched; `(value[, packed])` whether
  // `value` must use the iterator protocol instead of its indices.
  rt_arrayRecordNeedsIterator: (...args) => args.length === 0
    ? __arrayIterationPatched()
    : !(Array.isArray(args[0]) && Object.getPrototypeOf(args[0]) === Array.prototype
      && __lookupData(args[0], Symbol.iterator) === __intrinsicArrayValues
      && __lookupData(__ArrayIteratorPrototype, "next") === __intrinsicArrayIteratorNext),
  rt_arrayRecordLength: (array) => array.length,
  // A numeric typed array may be walked by index (HIR `typedArrayForOfAdmits`).
  rt_typedArrayForOfAdmits: (v) => ArrayBuffer.isView(v) && !(v instanceof DataView)
    && !(v instanceof BigInt64Array) && !(v instanceof BigUint64Array),
  rt_arrayRecordLiteral: (...values) => values,
  rt_arrayRecordCloseAbsent: () => !("return" in __ArrayIteratorPrototype),
  // ponytail: closes a fresh intrinsic iterator over `src`; JS cannot place its cursor at `index`.
  rt_arrayRecordClose: (src, index, done, error, throwing) => {
    if (done || !("return" in __ArrayIteratorPrototype)) return throwing ? error : undefined;
    const iter = __reflectApply(__intrinsicArrayValues, src, []);
    if (!throwing) return __iteratorClose(iter);
    try { __iteratorClose(iter); } catch (_) {}
    return error;
  },
  rt_iteratorNextMethod: (iter) => iter.next,
  rt_iteratorStep: (iter, next, read) => __iteratorStep(iter, next, read),
  rt_iteratorStepOutput: () => __iteratorStepValue,
  rt_iteratorCloseIfNotDone: (iter, done) => { if (!done) __iteratorClose(iter); },
  rt_iteratorCloseOnThrow: (iter, done, error) => {
    if (!done) { try { __iteratorClose(iter); } catch (_) {} }
    return error;
  },
  rt_iteratorRestAppend: (array, value) => { array.push(value); return array; },
  rt_iteratorRestToArray: (iter, next, done) => {
    const out = [];
    if (!done) while (!__iteratorStep(iter, next, true)) out.push(__iteratorStepValue);
    return out;
  },
  rt_getIterator: (v) => v !== null && v !== undefined && typeof v[Symbol.iterator] === "function"
    ? v[Symbol.iterator]() : v,
  rt_iterableToArray: (v) => __iterableToArray(v),
  rt_arrayIterationPatched: () => __arrayIterationPatched(),
  rt_requireObjectCoercible: (v) => {
    if (v == null) throw new TypeError('Cannot convert undefined or null to object');
    return v;
  },
  generator_new: (record, paramCount) => {
    const gen = Object.create(__GeneratorPrototype);
    __generatorRecords.set(gen, { record, nextOnly: paramCount === 1 });
    return gen;
  },
  // A cell holds a local that closures capture and mutate, so all of them share it.
  box_new: (value) => ({ value }),
  // A lexical binding's cell in its dead zone carries the binding's name under `__tdz`; reading
  // or assigning it throws until its declaration runs `box_init`. The mark is on the cell
  // because testing the value could run a Proxy trap of the program's.
  box_new_tdz: (name) => ({ value: undefined, [__tdz]: name }),
  box_get: (cell) => {
    if (cell[__tdz] !== undefined) __throwDeadZone(cell[__tdz]);
    return cell.value;
  },
  // The compiler's own read of a binding (see with_tdz_suppressed): undefined in its dead zone.
  box_peek: (cell) => cell.value,
  box_set: (cell, value) => {
    if (cell[__tdz] !== undefined) __throwDeadZone(cell[__tdz]);
    cell.value = value;
    return value;
  },
  box_init: (cell, value) => {
    if (cell[__tdz] !== undefined) cell[__tdz] = undefined;
    cell.value = value;
    return value;
  },
  // Console — args are already decoded by __bitsToJsValue
  console_log: (...args) => { console.log(...args); },
  console_warn: (...args) => { console.warn(...args); },
  console_error: (...args) => { console.error(...args); },
  console_log_multi: (args) => { if (Array.isArray(args)) console.log(...args); },
  // `console.<m>(...xs)`: the argument list arrives as one array.
  console_call_spread: (name, args) => { console[name](...(Array.isArray(args) ? args : [])); },

  // String core — args are already decoded JS values via __bitsToJsValue
  string_concat: (a, b) => String(a) + String(b),
  js_add: (a, b) => a + b,
  string_eq: (a, b) => a === b ? 1 : 0,
  string_len: (val) => {
    if (typeof val === 'string') return val.length;
    // A typed array's own `length` (a DataView has none, so it reads undefined).
    if (ArrayBuffer.isView(val)) return val.length;
    if (Array.isArray(val)) return val.length;
    if (typeof val === 'function' || __isPerryClosure(val)) return val.length;
    return 0;
  },
  jsvalue_to_string: (val) => String(val),
  jsvalue_to_template_string: (val) => `${val}`,
  is_truthy: (val) => {
    if (val === false || val === null || val === undefined || val === 0 || val === '') return 0;
    if (Number.isNaN(val)) return 0;
    return 1;
  },
  js_strict_eq: (a, b) => a === b ? 1 : 0,
  // `==` / `!=`: the emitter calls this for CompareOp::LooseEq / LooseNe.
  js_loose_eq: (a, b) => a == b ? 1 : 0,

  // Math
  math_floor: (x) => Math.floor(x),
  math_ceil: (x) => Math.ceil(x),
  math_round: (x) => Math.round(x),
  math_abs: (x) => Math.abs(x),
  math_sqrt: (x) => Math.sqrt(x),
  math_pow: (base, exp) => Math.pow(base, exp),
  math_random: () => Math.random(),
  math_log: (x) => Math.log(x),
  math_log2: (x) => Math.log2(x),
  math_log10: (x) => Math.log10(x),
  math_min: (a, b) => Math.min(a, b),
  math_max: (a, b) => Math.max(a, b),
  math_min_spread: (src) => Math.min(...src),
  math_max_spread: (src) => Math.max(...src),
  // Trig / exp / sign / trunc / cbrt / hypot / etc. (Issue #133 item 4)
  math_sin: (x) => Math.sin(x),
  math_cos: (x) => Math.cos(x),
  math_tan: (x) => Math.tan(x),
  math_asin: (x) => Math.asin(x),
  math_acos: (x) => Math.acos(x),
  math_atan: (x) => Math.atan(x),
  math_atan2: (y, x) => Math.atan2(y, x),
  math_sinh: (x) => Math.sinh(x),
  math_cosh: (x) => Math.cosh(x),
  math_tanh: (x) => Math.tanh(x),
  math_asinh: (x) => Math.asinh(x),
  math_acosh: (x) => Math.acosh(x),
  math_atanh: (x) => Math.atanh(x),
  math_exp: (x) => Math.exp(x),
  math_expm1: (x) => Math.expm1(x),
  math_log1p: (x) => Math.log1p(x),
  math_sign: (x) => Math.sign(x),
  math_trunc: (x) => Math.trunc(x),
  math_cbrt: (x) => Math.cbrt(x),
  math_hypot: (a, b) => Math.hypot(a, b),
  math_fround: (x) => Math.fround(x),
  math_clz32: (x) => Math.clz32(x),
  math_imul: (a, b) => Math.imul(a, b),
  date_now: () => Date.now(),
  js_typeof: (val) => __typeOf(val),
  parse_int: (val, radix) => parseInt(String(val), radix),
  parse_float: (val) => parseFloat(String(val)),
  js_mod: (a, b) => a % b,
  is_null_or_undefined: (val) => (val === null || val === undefined) ? 1 : 0,
  // SameValue: NaN is itself and 0 is not -0, unlike `===`.
  object_is: (a, b) => Object.is(a, b),
  // `import * as ns` used as a value: the source module's exports sorted on a null
  // prototype, tagged `Module`, not extensible. `values` pairs each export with its
  // value and `globals` each promoted-let export with its wasm global, read on every
  // access so the binding stays live.
  module_namespace: (id, values, globals) => {
    let ns = __moduleNamespaces.get(id);
    if (ns) return ns;
    ns = Object.create(null);
    const members = [...values, ...globals.map(([key, g]) => [key, undefined, g])];
    for (const [key, value, g] of members.sort(([a], [b]) => (a < b ? -1 : 1))) {
      if (g !== undefined) {
        const cell = wasmInstance.exports[`__wasm_global_${g}`];
        Object.defineProperty(ns, key, { get: () => toJsValue(u64ToF64(cell.value)), enumerable: true });
      } else {
        // Not writable, as an importer cannot assign an export.
        Object.defineProperty(ns, key, { value, enumerable: true });
      }
    }
    Object.defineProperty(ns, Symbol.toStringTag, { value: 'Module' });
    __moduleNamespaces.set(id, Object.preventExtensions(ns));
    return ns;
  },

  // Objects — args are plain JS values (obj is the object itself, key is a string, etc.)
  object_new: () => ({}),
  object_set: (obj, key, value) => {
    if (obj && typeof obj === 'object') obj[__hostKey(key)] = value; return obj;
  },
  object_get: (obj, key) => {
    if (!obj || typeof obj !== 'object') return undefined;
    return obj[__hostKey(key)];
  },
  // A literal's property is defined, so a setter on its prototype does not run.
  object_literal_define: (obj, key, value) => {
    if (obj && typeof obj === 'object') {
      Object.defineProperty(obj, key, { value, writable: true, enumerable: true, configurable: true });
    }
    return obj;
  },
  // One half of a pair: the other is undefined and keeps what an earlier half defined.
  object_literal_define_accessor: (obj, key, get, set) => {
    const desc = { __proto__: null, enumerable: true, configurable: true };
    if (get !== undefined) desc.get = __hostAccessor(get);
    if (set !== undefined) desc.set = __hostAccessor(set);
    return Object.defineProperty(obj, __memDispatch.to_property_key(key), desc);
  },
  // Only an object or null becomes the prototype; any other value is ignored.
  object_literal_set_prototype: (obj, proto) => {
    if (obj && typeof obj === 'object' && (proto === null || typeof proto === 'object' || typeof proto === 'function')) {
      Object.setPrototypeOf(obj, proto);
    }
    return obj;
  },
  object_set_prototype_of: (obj, proto) => Object.setPrototypeOf(obj, proto),
  // Object.getPrototypeOf boxes a primitive; Reflect.getPrototypeOf throws for one.
  object_get_prototype_of: (obj) => __programPrototype(obj, Object.getPrototypeOf(obj)),
  reflect_get_prototype_of: (obj) => __programPrototype(obj, Reflect.getPrototypeOf(obj)),
  // `super[key]` with HomeObject `home`: the lookup starts at home's [[Prototype]]
  // at call time (see __superGet, which also takes a class method's home).
  object_super_get: (home, receiver, key) => __superGet(home, key, receiver),
  object_get_dynamic: (obj, key) => {
    if (obj === null || obj === undefined) __throwNullReceiver(obj, key);
    if (typeof obj === 'symbol') return obj[__hostKey(key)];
    if (!__holdsProperties(obj)) return undefined;
    return obj[__hostKey(key)];
  },
  object_set_dynamic: (obj, key, value) => {
    if (__holdsProperties(obj)) obj[__hostKey(key)] = value;
  },
  object_delete: (obj, key) => { if (__holdsProperties(obj)) delete obj[String(key)]; },
  object_delete_dynamic: (obj, key) => { if (__holdsProperties(obj)) delete obj[__hostKey(key)]; },
  // `for (k in o)`: the enumerable string keys of o and its prototype chain, in the
  // order a `for...in` visits them. A primitive is boxed, so a string yields its indices.
  for_in_keys: (obj) => {
    const keys = [];
    if (obj !== null && obj !== undefined) for (const k in Object(obj)) keys.push(k);
    return keys;
  },
  object_keys: (obj) => __holdsProperties(obj) ? Object.keys(obj) : [],
  object_values: (obj) => __holdsProperties(obj) ? Object.keys(obj).map(k => obj[k]) : [],
  // Object.create keeps its own checks: a proto that is neither an object nor null throws.
  object_create: (proto, props) => {
    const obj = Object.create(proto);
    return props === undefined ? obj : Object.defineProperties(obj, __hostDescriptors(props));
  },
  // The target is checked, then the key converted once, before the descriptor's getters run.
  object_define_property: (obj, key, desc) => {
    if (!__holdsProperties(obj)) return Object.defineProperty(obj, key, desc);
    const k = __memDispatch.to_property_key(key);
    return Object.defineProperty(obj, k, __hostDescriptor(desc));
  },
  object_define_properties: (obj, props) => Object.defineProperties(obj, __hostDescriptors(props)),
  reflect_define_property: (obj, key, desc) => {
    if (!__holdsProperties(obj)) return Reflect.defineProperty(obj, key, desc);
    const k = __memDispatch.to_property_key(key);
    return Reflect.defineProperty(obj, k, __hostDescriptor(desc));
  },
  reflect_has: (obj, key) => {
    if (!__holdsProperties(obj)) return Reflect.has(obj, key);
    const k = __memDispatch.to_property_key(key);
    if (k !== 'funcIdx' && k !== 'captures') return Reflect.has(obj, k);
    // A closure's bookkeeping keys are also hidden from what inherits from it.
    for (let o = obj; o !== null; o = Reflect.getPrototypeOf(o)) {
      if (__memDispatch.object_has_own(o, k)) return true;
    }
    return false;
  },
  reflect_own_keys: (obj) => Reflect.ownKeys(obj).filter(k => !__isInternalKey(obj, k)),
  // An omitted receiver arrives as `undefined` and means the target.
  reflect_get: (obj, key, receiver) => {
    if (!__holdsProperties(obj)) return Reflect.get(obj, key);
    const k = __memDispatch.to_property_key(key);
    let holder = obj;
    if (k === 'funcIdx' || k === 'captures') {
      while (holder !== null && !__memDispatch.object_has_own(holder, k)) holder = Reflect.getPrototypeOf(holder);
      if (holder === null) return undefined;
    }
    return Reflect.get(holder, k, receiver === undefined ? obj : receiver);
  },
  reflect_set: (obj, key, value, receiver) => {
    if (!__holdsProperties(obj)) return Reflect.set(obj, key, value);
    const k = __memDispatch.to_property_key(key);
    return Reflect.set(obj, k, value, receiver === undefined ? obj : receiver);
  },
  reflect_delete_property: (obj, key) => {
    if (!__holdsProperties(obj)) return Reflect.deleteProperty(obj, key);
    const k = __memDispatch.to_property_key(key);
    return __isInternalKey(obj, k) || Reflect.deleteProperty(obj, k);
  },
  reflect_is_extensible: (obj) => Reflect.isExtensible(obj),
  reflect_prevent_extensions: (obj) => Reflect.preventExtensions(obj),
  reflect_set_prototype_of: (obj, proto) => Reflect.setPrototypeOf(obj, proto),
  reflect_get_own_property_descriptor: (obj, key) => __holdsProperties(obj)
    ? __memDispatch.object_get_own_property_descriptor(obj, key)
    : Reflect.getOwnPropertyDescriptor(obj, key),
  object_has_own: (obj, key) => {
    if (obj === null || obj === undefined) return Object.hasOwn(obj, key);
    const k = __memDispatch.to_property_key(key);
    return __hasOwn(obj, k) && !__isInternalKey(obj, k);
  },
  object_get_own_property_names: (obj) => Object.getOwnPropertyNames(obj).filter(k => !__isInternalKey(obj, k)),
  object_get_own_property_symbols: (obj) => Object.getOwnPropertySymbols(obj).filter(k => !__isInternalKey(obj, k)),
  object_get_own_property_descriptors: (obj) => {
    if (obj === null || obj === undefined) return Object.getOwnPropertyDescriptors(obj);
    const descs = {};
    for (const key of __memDispatch.reflect_own_keys(Object(obj))) {
      const value = __memDispatch.object_get_own_property_descriptor(obj, key);
      if (value === undefined) continue;
      Object.defineProperty(descs, key, { value, writable: true, enumerable: true, configurable: true });
    }
    return descs;
  },
  object_get_own_property_descriptor: (obj, key) => {
    if (obj === null || obj === undefined) return Object.getOwnPropertyDescriptor(obj, key);
    const k = __memDispatch.to_property_key(key);
    if (__isInternalKey(obj, k)) return undefined;
    const desc = Object.getOwnPropertyDescriptor(obj, k);
    if (desc && 'get' in desc) {
      desc.get = hostAccessorClosures.get(desc.get) ?? desc.get;
      desc.set = hostAccessorClosures.get(desc.set) ?? desc.set;
    }
    return desc;
  },
  object_entries: (obj) => __holdsProperties(obj) ? Object.entries(obj) : [],
  // `{ a, ...rest } = obj`: a new object with obj's own enumerable keys, symbols
  // included, except the pattern's keys, computed ones (symbols too) included
  // (CopyDataProperties). Defined, not assigned, so an own `__proto__` key stays
  // a data property.
  object_rest: (obj, exclude) => {
    const rest = {};
    if (obj === null || obj === undefined) return rest;
    const from = Object(obj);
    for (const key of Reflect.ownKeys(from)) {
      if (exclude.includes(key)) continue;
      const desc = Object.getOwnPropertyDescriptor(from, key);
      if (desc && desc.enumerable) {
        Object.defineProperty(rest, key, { value: from[key], writable: true, enumerable: true, configurable: true });
      }
    }
    return rest;
  },
  object_has_property: (obj, key) => {
    if (!__holdsProperties(obj)) return 0;
    return (__hostKey(key) in obj) ? 1 : 0;
  },
  object_coerce: (v) => Object(v),
  symbol_for: (key) => Symbol.for(key),
  symbol_well_known: (name) => Symbol[name] ?? (__missingWellKnownSymbols[name] ??= Symbol('Symbol.' + name)),
  symbol_new: (...desc) => Symbol(...desc),
  symbol_key_for: (sym) => Symbol.keyFor(sym),
  // `key in Object(v)` without handing the temporary wrapper back as a handle.
  object_coerce_has_property: (obj, key) => (__hostKey(key) in Object(obj)) ? 1 : 0,
  object_assign: (target, source) => {
    if (target == null) throw new TypeError('Cannot convert undefined or null to object');
    const t = Object(target);
    if (source != null) Object.assign(t, source);
    return t;
  },

  // Arrays — args are plain JS values (arr is the array itself, etc.)
  array_new: () => [],
  // GetTemplateObject: the first evaluation of a site freezes `cooked` with a frozen,
  // non-enumerable `raw`; every evaluation of that site returns the same object.
  tagged_template: (siteHi, siteLo, cooked, raw) => {
    const key = siteHi + ':' + siteLo;
    let strings = __taggedTemplates.get(key);
    if (strings === undefined) {
      Object.defineProperty(cooked, 'raw', { value: Object.freeze(raw) });
      strings = Object.freeze(cooked);
      __taggedTemplates.set(key, strings);
    }
    return strings;
  },
  template_raw: (strings) => strings.raw,
  // `new Array(x)`: single number = length (ES2015 §22.1.1), else element.
  array_constructor_single: (value) => {
    if (typeof value === 'number') {
      if (!Number.isInteger(value) || value < 0 || value > 0xFFFFFFFF) {
        throw new RangeError('Invalid array length');
      }
      return new Array(value);
    }
    return [value];
  },
  // `[a, , b]`: a hole adds to the length without creating an element.
  array_push_hole: (arr) => { if (Array.isArray(arr)) arr.length += 1; return arr; },
  // `a.keys()` / `a.entries()` / `a.values()`: the method the receiver holds, which a
  // program may have replaced with a Perry closure.
  array_keys: (arr) => __jsMethodInvoke(__jsMethodGet(arr, 'keys'), []),
  array_entries: (arr) => __jsMethodInvoke(__jsMethodGet(arr, 'entries'), []),
  array_values: (arr) => __jsMethodInvoke(__jsMethodGet(arr, 'values'), []),
  // Every argument in one `push` call, so `a.push(x, y)` is the single call JS makes.
  array_push: (arr, ...values) => { if (Array.isArray(arr)) arr.push(...values); return arr; },
  array_pop: (arr) => { if (!Array.isArray(arr) || arr.length === 0) return undefined; return arr.pop(); },
  array_get: (arr, index) => {
    if (!Array.isArray(arr)) return undefined;
    return arr[typeof index === 'number' ? index : index];
  },
  array_set: (arr, index, value) => { if (Array.isArray(arr)) arr[typeof index === 'number' ? index : index] = value; },
  array_length: (arr) => Array.isArray(arr) ? arr.length : 0,
  array_slice: (arr, start, end) => (__arrayOrTyped(arr) ? arr.slice(start, end) : []),
  array_splice: (arr, start, deleteCount, ...items) => {
    if (!Array.isArray(arr)) return [];
    const s = typeof start === 'number' ? start : 0;
    const dc = deleteCount === undefined ? arr.length - s : deleteCount;
    // Non-numeric start must reach splice uncoerced: JS ToIntegerOrInfinity
    // coerces "1" to 1, while the pre-coerced 0 silently shifts insertions.
    return arr.splice(typeof start === 'number' ? s : start, dc, ...items);
  },
  array_shift: (arr) => { if (!Array.isArray(arr) || arr.length === 0) return undefined; return arr.shift(); },
  array_unshift: (arr, value) => { if (Array.isArray(arr)) arr.unshift(value); },
  // The host join owns element conversion (nested arrays, nullish elements) and the
  // separator's: an undefined one is ",", not "undefined".
  array_join: (arr, ...separator) => {
    if (__arrayOrTyped(arr)) return arr.join(...separator);
    // Another object's `join` with at most one argument (a path module value): its own method.
    return arr !== null && typeof arr === 'object' && typeof arr.join === 'function'
      ? arr.join(...separator) : '';
  },
  array_index_of: (arr, value, fromIndex) => { if (!__arrayOrTyped(arr)) return -1; return arr.indexOf(value, fromIndex); },
  array_includes: (arr, value, fromIndex) => { if (!__arrayOrTyped(arr)) return 0; return arr.includes(value, fromIndex) ? 1 : 0; },
  // fromIndex goes through only when the call passes one: an explicit `undefined`
  // searches from index 0, not from the end.
  array_last_index_of: (arr, value, ...fromIndex) => __arrayOrTyped(arr) ? arr.lastIndexOf(value, ...fromIndex) : -1,
  array_concat: (a1, a2) => (Array.isArray(a1) ? a1 : []).concat(Array.isArray(a2) ? a2 : []),
  array_reverse: (arr) => { if (__arrayOrTyped(arr)) arr.reverse(); return arr; },
  array_flat: (arr) => Array.isArray(arr) ? arr.flat() : [],
  array_is_array: (val) => Array.isArray(val) ? 1 : 0,
  array_from: (val) => Array.from(val),
  // `Array.from(value, mapFn, thisArg)`: mapFn receives (element, index), with `this`
  // bound to thisArg. An undefined mapFn maps nothing; any other value that is not
  // callable is a TypeError before `value` is read. An exception mapFn left pending is
  // thrown here, so the host stops and closes the iterator.
  array_from_mapped: (val, fn, thisArg) => {
    if (fn === undefined) return Array.from(val);
    if (__typeOf(fn) !== 'function') {
      const what = fn === null ? 'object null' : typeof fn === 'string' ? `string "${fn}"`
        : ['object', 'bigint', 'symbol'].includes(typeof fn) ? typeof fn : `${typeof fn} ${fn}`;
      throw new TypeError(`${what} is not a function`);
    }
    return Array.from(val, (v, i) => {
      const mapped = __memDispatch.reflect_apply(fn, thisArg, [v, i]);
      __memDispatch.propagate_exception(true);
      return mapped;
    });
  },
  // `[...source]`: any iterable source (a Set, a Map, an iterator) spreads its values.
  // One push per value: `push(...source)` passes each value as an argument and
  // overflows the stack for a large source.
  array_push_spread: (target, source) => {
    const iterate = source?.[Symbol.iterator];
    if (Array.isArray(target) && typeof iterate === 'function') {
      const it = __reflectApply(iterate, source, []);
      const next = it.next;
      while (!__iteratorStep(it, next, true)) target.push(__iteratorStepValue);
    }
    return target;
  },

  // String methods — args are plain JS strings
  string_charAt: (str, idx) => String(str).charAt(idx),
  string_substring: (str, start, end) => String(str).substring(start, end),
  // Codegen picks these five bridges by method name alone and passes every argument.
  string_indexOf: (str, ...args) => __jsMethodInvoke(__jsMethodGet(str, 'indexOf'), args),
  string_slice: (str, ...args) => __jsMethodInvoke(__jsMethodGet(str, 'slice'), args),
  string_toLowerCase: (str) => String(str).toLowerCase(),
  string_toUpperCase: (str) => String(str).toUpperCase(),
  string_trim: (str) => String(str).trim(),
  string_includes: (str, ...args) => __jsMethodInvoke(__jsMethodGet(str, 'includes'), args),
  string_startsWith: (str, ...args) => __jsMethodInvoke(__jsMethodGet(str, 'startsWith'), args),
  string_endsWith: (str, ...args) => __jsMethodInvoke(__jsMethodGet(str, 'endsWith'), args),
  string_replace: (str, pattern, replacement) => {
    const s = String(str);
    const p = (pattern instanceof RegExp) ? pattern : String(pattern);
    return s.replace(p, String(replacement));
  },
  string_split: (str, delim) => String(str).split(String(delim)),
  string_fromCharCode: (code) => String.fromCharCode(code),
  string_padStart: (str, len, fill) => String(str).padStart(len, String(fill)),
  string_padEnd: (str, len, fill) => String(str).padEnd(len, String(fill)),
  string_repeat: (str, count) => String(str).repeat(count),
  string_match: (str, regex) => {
    const s = String(str);
    const re = (regex instanceof RegExp) ? regex : new RegExp(String(regex));
    const result = s.match(re);
    if (!result) return null;
    return Array.from(result);
  },

  // Closures — WASM functions now use i64 params/returns (BigInt in JS).
  // Captures are stored as BigInt (i64 NaN-boxed bits).
  // __jsValueToBits converts JS values to BigInt for WASM calls.
  // __bitsToJsValue converts BigInt return values back to JS.
  // A function's `__FnInfo`, made once per function before any of its closures.
  fn_info: (name, length, protoKind, constructible) =>
    new __FnInfo(name, length, protoKind, 0, constructible === true || constructible === 1),
  closure_new: (funcIdx, captureCount, receivesThis, info) =>
    receivesThis
      ? new __PerryReceiverClosure(funcIdx, captureCount, info)
      : new __PerryClosure(funcIdx, captureCount, info),
  // A class constructor's `__FnInfo`, registered with the class's methods and the same
  // arguments, kept on the class's template (see __classCtor).
  class_set_ctor: (classId, _name, funcIdx, _protoKind, length) => {
    const cls = String(classId);
    __classTemplate(cls).ctor = new __FnInfo(cls, length, 0, funcIdx);
  },
  // A function declaration used as a value: one closure per function, so it keeps its
  // identity and properties across reads, with the `prototype` object an ordinary
  // function has (`prototype.constructor` is the function).
  function_value: (funcIdx, info) => {
    let fn = __functionValues.get(funcIdx);
    if (!fn) {
      fn = new __PerryClosure(funcIdx, 0, info);
      Object.defineProperty(fn, 'length', { value: info?.length ?? 0, configurable: true });
      Object.defineProperty(fn, 'name', { value: info?.name ?? '', configurable: true });
      const prototype = {};
      Object.defineProperty(prototype, 'constructor', { value: fn, writable: true, configurable: true });
      Object.defineProperty(fn, 'prototype', { value: prototype, writable: true });
      __functionValues.set(funcIdx, fn);
    }
    return fn;
  },
  // `F.prototype = proto`. A class's `prototype` is read-only: the store is ignored,
  // or a TypeError in strict code.
  function_set_prototype: (fn, proto, strict) => {
    if ((!__holdsProperties(fn) || !Reflect.set(fn, 'prototype', proto)) && strict) {
      throw new TypeError(`Cannot assign to read only property 'prototype' of ${typeof fn}`);
    }
    return proto;
  },
  closure_this: () => {
    const receiver = __closureReceiver;
    __closureReceiver = undefined;
    return receiver;
  },
  closure_set_capture: (closure, idx, value) => {
    if (closure) closure.captures[idx | 0] = __jsValueToBits(value);
    return closure;
  },
  closure_call_0: (closure) => {
    if (typeof closure === 'function') return __callHostFunction(closure, []);
    if (!closure || typeof closure.funcIdx === 'undefined' || !wasmInstance) return undefined;
    const fn = wasmInstance.exports.__indirect_function_table?.get(closure.funcIdx | 0);
    if (!fn) return undefined;
    // Pad for omitted TS optional params (Issue #1035).
    const padded = __padBigintArgs(fn, closure.captures.length, []);
    return __bitsToJsValue(fn(...closure.captures, ...padded));
  },
  closure_call_1: (closure, a0) => {
    if (typeof closure === 'function') return __callHostFunction(closure, [a0]);
    if (!closure || typeof closure.funcIdx === 'undefined' || !wasmInstance) return undefined;
    const fn = wasmInstance.exports.__indirect_function_table?.get(closure.funcIdx | 0);
    if (!fn) return undefined;
    const padded = __padBigintArgs(fn, closure.captures.length, [__jsValueToBits(a0)]);
    return __bitsToJsValue(fn(...closure.captures, ...padded));
  },
  closure_call_2: (closure, a0, a1) => {
    if (typeof closure === 'function') return __callHostFunction(closure, [a0, a1]);
    if (!closure || typeof closure.funcIdx === 'undefined' || !wasmInstance) return undefined;
    const fn = wasmInstance.exports.__indirect_function_table?.get(closure.funcIdx | 0);
    if (!fn) return undefined;
    const padded = __padBigintArgs(fn, closure.captures.length, [__jsValueToBits(a0), __jsValueToBits(a1)]);
    return __bitsToJsValue(fn(...closure.captures, ...padded));
  },
  closure_call_3: (closure, a0, a1, a2) => {
    if (typeof closure === 'function') return __callHostFunction(closure, [a0, a1, a2]);
    if (!closure || typeof closure.funcIdx === 'undefined' || !wasmInstance) return undefined;
    const fn = wasmInstance.exports.__indirect_function_table?.get(closure.funcIdx | 0);
    if (!fn) return undefined;
    const padded = __padBigintArgs(fn, closure.captures.length, [__jsValueToBits(a0), __jsValueToBits(a1), __jsValueToBits(a2)]);
    return __bitsToJsValue(fn(...closure.captures, ...padded));
  },
  // `new callee(...args)` with a callee known only at run time (`new Map()` reaches here
  // through `global_property`). A host constructor must be constructed: called without
  // `new`, Map / Set / URLSearchParams throw. A Perry closure keeps the plain call the
  // closure_call_N bridges make, for any number of arguments.
  new_dynamic: (callee, ...args) => {
    if (typeof callee === 'function') return __constructHostFunction(callee, args);
    if (!callee || typeof callee.funcIdx === 'undefined' || !wasmInstance) return undefined;
    const fn = wasmInstance.exports.__indirect_function_table?.get(callee.funcIdx | 0);
    if (!fn) return undefined;
    const padded = __padBigintArgs(fn, callee.captures.length, args.map(__jsValueToBits));
    return __bitsToJsValue(fn(...callee.captures, ...padded));
  },
  reflect_apply: (fn, thisArg, args) => {
    const argArr = Array.isArray(args) ? args : args !== null && typeof args === 'object' ? Array.from(args) : [];
    if (__classMethodFns.has(fn)) return __reflectApply(fn, thisArg, argArr);
    if (typeof fn === 'function') return __callHostFunction(fn, argArr, thisArg);
    return __callClosureMethod(fn, thisArg, argArr);
  },
  // Four or more arguments: `closure_call_n(closure, a0, a1, ...)`.
  closure_call_n: (closure, ...args) => __memDispatch.closure_call_spread(closure, args),
  closure_call_spread: (closure, args) => {
    const argArr = Array.isArray(args) ? args : [];
    if (typeof closure === 'function') return __callHostFunction(closure, argArr);
    if (!closure || typeof closure.funcIdx === 'undefined' || !wasmInstance) return undefined;
    const fn = wasmInstance.exports.__indirect_function_table?.get(closure.funcIdx | 0);
    if (!fn) return undefined;
    const padded = __padBigintArgs(fn, closure.captures.length, argArr.map(v => __jsValueToBits(v)));
    // A void function's export returns `undefined`, not bits.
    const result = fn(...closure.captures, ...padded);
    return result === undefined ? undefined : __bitsToJsValue(result);
  },
  // `obj.name(...xs)` / `obj[key](...xs)`: the member is read and invoked as the async
  // path does, so an own property wins and a non-callable one throws.
  method_call_spread: (obj, name, args) => __jsMethodInvoke(__jsMethodGet(obj, name), args),

  // Array higher-order methods — WASM callbacks use i64 (BigInt) params/returns.
  array_map: (arr, cb) => {
    const call = __arrayOrTyped(arr) ? __arrayCallback(cb) : undefined;
    if (!call) return [];
    return arr.map((v, i) => __bitsToJsValue(call(__jsValueToBits(v), __jsValueToBits(i), __jsValueToBits(arr))));
  },
  array_filter: (arr, cb) => {
    const call = __arrayOrTyped(arr) ? __arrayCallback(cb) : undefined;
    if (!call) return [];
    return arr.filter((v, i) => {
      const r = call(__jsValueToBits(v), __jsValueToBits(i), __jsValueToBits(arr));
      const rv = __bitsToJsValue(r);
      if (rv === true) return true;
      if (rv === false || rv === null || rv === undefined) return false;
      return !!rv;
    });
  },
  // `forEach` is dispatched by name, so a Set or a Map receiver reaches it too.
  array_forEach: (arr, cb) => {
    const isCollection = __arrayOrTyped(arr) || arr instanceof Set || arr instanceof Map;
    const call = isCollection ? __arrayCallback(cb) : undefined;
    if (!call) return;
    arr.forEach((v, i) => call(__jsValueToBits(v), __jsValueToBits(i), __jsValueToBits(arr)));
  },
  array_reduce: (arr, cb, initial) => {
    const call = __arrayOrTyped(arr) ? __arrayCallback(cb) : undefined;
    if (!call) return undefined;
    let acc = initial === undefined ? __jsValueToBits(arr[0]) : __jsValueToBits(initial);
    const startIdx = initial === undefined ? 1 : 0;
    for (let i = startIdx; i < arr.length; i++) acc = call(acc, __jsValueToBits(arr[i]), __jsValueToBits(i), __jsValueToBits(arr));
    return __bitsToJsValue(acc);
  },
  array_find: (arr, cb) => {
    const call = __arrayOrTyped(arr) ? __arrayCallback(cb) : undefined;
    if (!call) return undefined;
    for (let i = 0; i < arr.length; i++) {
      // The element the predicate saw, whatever the predicate writes.
      const v = arr[i];
      if (__bitsToJsValue(call(__jsValueToBits(v), __jsValueToBits(i), __jsValueToBits(arr)))) return v;
    }
    return undefined;
  },
  array_find_index: (arr, cb) => {
    const call = __arrayOrTyped(arr) ? __arrayCallback(cb) : undefined;
    if (!call) return -1;
    for (let i = 0; i < arr.length; i++) { if (__bitsToJsValue(call(__jsValueToBits(arr[i]), __jsValueToBits(i), __jsValueToBits(arr)))) return i; }
    return -1;
  },
  array_find_last: (arr, cb) => __reflectApply(Array.prototype.findLast, arr, [__hostPredicate(cb)]),
  array_find_last_index: (arr, cb) => __reflectApply(Array.prototype.findLastIndex, arr, [__hostPredicate(cb)]),
  array_sort: (arr, cb) => {
    if (!__arrayOrTyped(arr)) return arr;
    if (cb === undefined || cb === null) { arr.sort(); return arr; }
    const call = __arrayCallback(cb);
    if (!call) { arr.sort(); return arr; }
    arr.sort((a, b) => { const r = call(__jsValueToBits(a), __jsValueToBits(b)); return __bitsToJsValue(r); });
    return arr;
  },
  // `reduceRight`, the change-by-copy methods and `copyWithin` run the host's own, so
  // hole handling, argument coercions and errors are the host's. `initial` is empty when
  // the call passes none: an explicit undefined is an initial value.
  array_reduce_right: (arr, cb, ...initial) => {
    const call = __arrayCallback(cb);
    const fn = call ? (...args) => __bitsToJsValue(call(...args.map(__jsValueToBits))) : cb;
    return __reflectApply(Array.prototype.reduceRight, arr, [fn, ...initial]);
  },
  array_to_reversed: (arr) => __reflectApply(Array.prototype.toReversed, arr, []),
  array_to_sorted: (arr) => __reflectApply(Array.prototype.toSorted, arr, []),
  array_to_sorted_cmp: (arr, cb) => {
    const call = __arrayCallback(cb);
    const cmp = call ? (a, b) => __bitsToJsValue(call(__jsValueToBits(a), __jsValueToBits(b))) : cb;
    return __reflectApply(Array.prototype.toSorted, arr, [cmp]);
  },
  array_to_spliced: (arr, start, deleteCount, ...items) => __reflectApply(Array.prototype.toSpliced, arr, [start, deleteCount, ...items]),
  array_with: (arr, index, value) => __reflectApply(Array.prototype.with, arr, [index, value]),
  array_copy_within: (arr, target, start, end) => __reflectApply(Array.prototype.copyWithin, arr, [target, start, end]),
  array_some: (arr, cb) => __arrayOrTyped(arr) && arr.some(__hostPredicate(cb)) ? 1 : 0,
  array_every: (arr, cb) => __arrayOrTyped(arr) && arr.every(__hostPredicate(cb)) ? 1 : 0,

  // Classes — args are plain JS values. obj is the object, className/methodName are strings.
  // class_new returns a plain object carrying its class name (see __classInstance).
  // class_set_method/class_call_method interact with WASM indirect call table.
  class_new: (className, ctorIdx) => __classInstance(__classNoteCtorSlot(className, ctorIdx)),
  // `new C()` where C's chain of user classes ends at the built-in `base` (Map, Array,
  // ...): the built-in object itself, on C's prototype.
  class_new_host: (className, ctorIdx, base) => {
    const cls = __classNoteCtorSlot(className, ctorIdx);
    __linkHostBase(cls, String(base));
    return Object.setPrototypeOf(Reflect.construct(globalThis[String(base)], []), __classProto(cls));
  },
  // `super(...args)` into the built-in an instance from class_new_host was made from.
  // A collection's entries go through the instance's `set`/`add` (see __addMapEntries).
  // Array elements are own data properties and a Date's time value is
  // set directly, past any accessor or override on the subclass.
  host_super_init: (obj, args) => {
    const a = Array.isArray(args) ? args : [];
    if (obj instanceof Map || obj instanceof WeakMap) {
      if (a[0] != null) __addMapEntries(obj, a[0]);
    } else if (obj instanceof Set || obj instanceof WeakSet) {
      if (a[0] != null) {
        const add = __hostAdder(obj, 'add');
        for (const v of a[0]) add(v);
      }
    } else if (Array.isArray(obj)) {
      const made = Array(...a);
      obj.length = made.length;
      for (const i of Object.keys(made)) {
        Object.defineProperty(obj, i, { value: made[i], writable: true, enumerable: true, configurable: true });
      }
    } else if (obj instanceof Date) {
      __reflectApply(Date.prototype.setTime, obj, [new Date(...a).getTime()]);
    }
    return obj;
  },
  class_ref: (className, ctorIdx) => __classRef(String(className), ctorIdx | 0),
  class_fresh: (className, ctorIdx, caps, base, init) =>
    __classEvaluate(String(className), ctorIdx | 0, caps, base, init | 0),
  class_eval_begin: (className, ctorIdx, base, init) => {
    const ctor = __classEvaluate(String(className), ctorIdx | 0, [], base, init | 0);
    __classDefining.push(ctor);
    return ctor;
  },
  class_eval_slot: (className, slot, key) => { __defineHidden(__classDefiningTop(), String(slot), key); },
  class_eval_caps: (className, caps) => {
    if (Array.isArray(caps)) __evaluationOf(__classDefiningTop()).caps = caps;
  },
  class_eval_static: (className, name, value) => {
    Object.defineProperty(__classDefiningTop(), String(name),
      { value, writable: true, configurable: true, enumerable: true });
  },
  class_eval_static_computed: (className, slot, value) => {
    const ctor = __classDefiningTop();
    Object.defineProperty(ctor, ctor[String(slot)], { value, writable: true, configurable: true, enumerable: true });
  },
  class_eval_block: (className, funcIdx) => {
    if ((funcIdx | 0) >= 0) __classStaticRun(String(className), __classDefiningTop(), funcIdx | 0);
  },
  class_eval_end: (className) => __classDefining.pop(),
  class_define_computed: (className, ctorIdx, key, kind, isStatic, a, b, protoKind, length) =>
    __classDefineComputed(String(className), ctorIdx | 0, key, kind | 0, !!isStatic, a | 0, b | 0,
      (kind | 0) === 0 ? new __FnInfo(__methodKeyName(key), length | 0, protoKind, a | 0) : undefined),
  // `static [key] = value` of a class declared once.
  class_static_define: (className, ctorIdx, key, value) => {
    const cls = String(className);
    Object.defineProperty(__classDefiningOf(cls) || __classRef(cls, ctorIdx | 0), key,
      { value, writable: true, configurable: true, enumerable: true });
  },
  class_static_this: (className, ctorIdx) => {
    let armed = __classStaticThis;
    // A receiver armed for one static method (`method`) is that method's alone.
    while (armed && armed.method !== undefined) armed = armed.outer;
    if (armed && armed.template === String(className)) return armed.value;
    return __classRef(String(className), ctorIdx | 0);
  },
  // A static method's `this`, read once on entry: the receiver armed for it, which it
  // consumes, else what class_static_this answers.
  class_static_method_this: (className, ctorIdx, methodName) => {
    const armed = __classStaticThis;
    if (armed && armed.method === String(methodName) && armed.template === String(className)) {
      __classStaticThis = armed.outer;
      return armed.value;
    }
    return __memDispatch.class_static_this(className, ctorIdx);
  },
  // A computed instance field: its key is the hidden slot its class definition
  // resolved, on the instance's evaluation or on the class.
  class_init_computed_field: (className, slot, instance, value) => {
    if (!instance || typeof instance !== 'object') return;
    const name = String(slot);
    const ev = __instanceEvaluationOf(instance);
    let key;
    if (ev && __hasOwn(ev, name)) key = ev[name];
    else key = (classStaticTable[String(className)] || {})[name];
    Object.defineProperty(instance, key, { value, writable: true, configurable: true, enumerable: true });
  },
  // ToPropertyKey, object-to-primitive conversion included (`Object(Symbol.iterator)`).
  to_property_key: (v) => Reflect.ownKeys({ [__hostKey(v)]: 0 })[0],
  // A refresh of a path that never evaluated the class gets `undefined`: a no-op.
  class_env_refresh: (ctor, caps) => {
    const evaluation = __evaluationOf(ctor);
    if (evaluation && Array.isArray(caps)) evaluation.caps = caps;
    return ctor;
  },
  class_env_get: (className, index, receiver) => __classEnvCaps(receiver, String(className))[index | 0],
  // A constructor's publish of its capture params never overwrites a capture with
  // a param the caller left out (see `class_env.rs` in perry-codegen).
  class_env_set: (className, index, receiver, value, publish) => {
    if (!(publish && value === undefined)) __classEnvCaps(receiver, String(className))[index | 0] = value;
    return value;
  },
  class_env_stamp: (className, instance, evaluation) => {
    const e = __evaluationOf(evaluation);
    // class_new built `new C()` on the class's prototype (or another evaluation's).
    if (e && instance && typeof instance === 'object' && __classOf(instance) === e.template) {
      const proto = Object.getPrototypeOf(instance);
      if (proto !== evaluation.prototype && (proto === __classProto(e.template) || __instanceEvaluationOf(proto) !== undefined)) {
        Object.setPrototypeOf(instance, evaluation.prototype);
      }
    }
    return instance;
  },
  class_env_current: (className, receiver) => __classEvaluationOf(receiver, String(className)),
  class_register_captures: (className, caps) => {
    if (Array.isArray(caps)) __classTemplate(String(className)).slots = caps;
  },
  // The decl-site snapshot (`RegisterClassCaptures`) unless it is `undefined`, or the
  // new-site param first when `preferFallback` says the param wins.
  class_capture_value: (className, index, fallback, preferFallback) => {
    const snapshot = __classTemplate(String(className)).slots[index | 0];
    if (preferFallback) return fallback !== undefined ? fallback : snapshot;
    return snapshot !== undefined ? snapshot : fallback;
  },
  // `obj instanceof C` where C is a class-expression evaluation: an instance of the
  // template answers for the evaluation that built it.
  class_instanceof_value: (classId, obj, ctor) => {
    const e = __evaluationOf(ctor);
    if (e && obj && typeof obj === 'object' && __instanceClassOf(obj) === e.template) {
      return (__instanceEvaluationOf(obj) || __classTemplate(e.template).first) === ctor;
    }
    return __memDispatch.class_instanceof(obj, classId) === 1;
  },
  class_set_method: (classId, methodName, funcIdx, protoKind, length) => {
    const cls = String(classId);
    const name = String(methodName);
    if (!classMethodTable[cls]) classMethodTable[cls] = {};
    classMethodTable[cls][name] = new __FnInfo(name, length, protoKind, funcIdx);
  },
  // A class value made before registration gets the method too.
  class_set_static_method: (classId, methodName, funcIdx, protoKind, length) => {
    const cls = String(classId);
    const name = String(methodName);
    (classStaticMethodTable[cls] ||= Object.create(null))[name] = new __FnInfo(name, length, protoKind, funcIdx);
    __classStaticMethodValues.get(cls)?.delete(name);
    const ref = __classRefs.get(cls);
    if (ref) __defineHidden(ref, name, __classStaticMethodValue(cls, name));
  },
  // A private accessor (`#x`) is not a property.
  class_set_accessor: (classId, name, funcIdx, code) => {
    const key = String(name);
    if (key.startsWith('#')) return;
    const pair = __classAccessorPair(code & 2 ? classStaticAccessorTable : classAccessorTable, String(classId), key, false);
    pair[code & 1 ? 'set' : 'get'] = funcIdx | 0;
  },
  class_call_method: (obj, methodNameId, argsArr) => {
    // methodNameId is a plain number (string table index), not a decoded JS value
    const mname = stringTable[methodNameId | 0];
    // A static member of a class value.
    if (typeof obj === 'function') {
      const member = obj[mname];
      if (typeof member === 'function') return __callHostFunction(member, Array.isArray(argsArr) ? argsArr : [], obj);
    }
    if (obj && __classOf(obj)) {
      let cls = __classOf(obj);
      while (cls) {
        const methods = classMethodTable[cls];
        if (methods && mname in methods) {
          const fn = wasmInstance?.exports.__indirect_function_table?.get(methods[mname].funcIdx);
          if (fn) {
            const args = Array.isArray(argsArr) ? argsArr : [];
            // WASM functions use i64 (BigInt) params/returns.
            // Pad for omitted TS optional params (Issue #1035).
            const padded = __padBigintArgs(fn, 1, args.map(v => __jsValueToBits(v)));
            return __bitsToJsValue(fn(__jsValueToBits(obj), ...padded));
          }
        }
        cls = classParentTable[cls] || null;
      }
    }
    // Fallback to UI method dispatch
    const uiMethodMap = {
      addChild: "perry_ui_widget_add_child", removeAllChildren: "perry_ui_widget_remove_all_children",
      setBackground: "perry_ui_set_background", setForeground: "perry_ui_set_foreground",
      setFontSize: "perry_ui_set_font_size", setFontWeight: "perry_ui_set_font_weight",
      setFontFamily: "perry_ui_set_font_family", setPadding: "perry_ui_set_padding",
      setFrame: "perry_ui_set_frame", setCornerRadius: "perry_ui_set_corner_radius",
      setBorder: "perry_ui_set_border", setOpacity: "perry_ui_set_opacity",
      setEnabled: "perry_ui_set_enabled", setTooltip: "perry_ui_set_tooltip",
      setControlSize: "perry_ui_set_control_size",
      animateOpacity: "perry_ui_animate_opacity", animatePosition: "perry_ui_animate_position",
      setOnClick: "perry_ui_set_on_click", setOnHover: "perry_ui_set_on_hover",
      setOnDoubleClick: "perry_ui_set_on_double_click",
      get: "perry_ui_state_get", set: "perry_ui_state_set", create: "perry_ui_state_create",
      bindText: "perry_ui_state_bind_text", bindTextNumeric: "perry_ui_state_bind_text_numeric",
      bindSlider: "perry_ui_state_bind_slider", bindToggle: "perry_ui_state_bind_toggle",
      bindVisibility: "perry_ui_state_bind_visibility", bindForEach: "perry_ui_state_bind_foreach",
      onChange: "perry_ui_state_on_change",
      setString: "perry_ui_text_set_string", setSelectable: "perry_ui_text_set_selectable",
      setBordered: "perry_ui_button_set_bordered", setTitle: "perry_ui_button_set_title",
      setTextColor: "perry_ui_button_set_text_color", setImage: "perry_ui_button_set_image",
      fillRect: "perry_ui_canvas_fill_rect", strokeRect: "perry_ui_canvas_stroke_rect",
      clearRect: "perry_ui_canvas_clear_rect", fillGradient: "perry_ui_canvas_fill_gradient", setFillColor: "perry_ui_canvas_set_fill_color",
      setStrokeColor: "perry_ui_canvas_set_stroke_color", beginPath: "perry_ui_canvas_begin_path",
      moveTo: "perry_ui_canvas_move_to", lineTo: "perry_ui_canvas_line_to",
      arc: "perry_ui_canvas_arc", closePath: "perry_ui_canvas_close_path",
      fill: "perry_ui_canvas_fill", stroke: "perry_ui_canvas_stroke",
      setLineWidth: "perry_ui_canvas_set_line_width", fillText: "perry_ui_canvas_fill_text",
      setFont: "perry_ui_canvas_set_font", drawImage: "perry_ui_canvas_draw_image",
      setChild: "perry_ui_scrollview_set_child", focus: "perry_ui_textfield_focus",
      setWidth: "perry_ui_widget_set_width", setHeight: "perry_ui_widget_set_height",
      matchParentWidth: "perry_ui_widget_match_parent_width",
      matchParentHeight: "perry_ui_widget_match_parent_height",
      setHidden: "perry_ui_set_widget_hidden", setEdgeInsets: "perry_ui_widget_set_edge_insets",
      setShadow: "perry_ui_widget_set_shadow",
      run: "perry_ui_app_run", setBody: "perry_ui_app_set_body",
    };
    const uiFnName = uiMethodMap[mname];
    if (uiFnName) {
      const fn = __perryUiDispatch[uiFnName]; if (!fn) return undefined;
      const args = Array.isArray(argsArr) ? argsArr : [];
      return fn(obj, ...args);
    }
    return undefined;
  },
  // A class method's [[HomeObject]] names its class and side: the class's prototype is
  // its method table, not a host object (see __superGet).
  class_method_home: (className, isStatic) => ({ __classHome__: String(className), isStatic: !!isStatic }),
  // A null parent is `extends null`; the parent walks end there as at a root class.
  class_extends_null: (className) => { classParentTable[String(className)] = null; },
  // `class A extends F` with a user function F: A's prototype inherits F's current one.
  class_extends_value: (className, value) => {
    if (__isPerryClosure(value) && (value.prototype === null || __holdsProperties(value.prototype))) {
      __classFunctionParentProtos.set(String(className), value.prototype);
    }
  },
  class_get_field: (obj, name) => {
    if (obj === null || obj === undefined) __throwNullReceiver(obj, name);
    if (!__holdsProperties(obj) && typeof obj !== 'symbol') return undefined;
    return obj[String(name)];
  },
  class_set_field: (obj, name, value) => {
    if (__holdsProperties(obj)) obj[String(name)] = value;
  },
  // A named field is defined: an inherited accessor or read-only property does not see it.
  class_init_field: (obj, name, value) => {
    if (!__holdsProperties(obj)) return;
    const key = String(name);
    if (key in obj) Object.defineProperty(obj, key, { value, writable: true, configurable: true, enumerable: true });
    else obj[key] = value;
  },
  // The first store is the initializer, which defines the field over an intrinsic
  // property or static method of that name; a later one is an assignment.
  class_set_static: (classId, name, value, ctorIdx) => {
    const cls = String(classId);
    const key = String(name);
    if (__isComputedKeySlot(key)) {
      (classStaticTable[cls] ||= {})[key] = value;
      return value;
    }
    const ref = __classRef(cls, ctorIdx | 0);
    const { fields } = __classTemplate(cls);
    if (fields.has(key)) ref[key] = value;
    else Object.defineProperty(ref, key, { value, writable: true, configurable: true, enumerable: true });
    fields.add(key);
    return value;
  },
  class_get_static: (classId, name, ctorIdx) => {
    const cls = String(classId);
    const key = String(name);
    return __isComputedKeySlot(key) ? (classStaticTable[cls] || {})[key] : __classRef(cls, ctorIdx | 0)[key];
  },
  class_instanceof: (obj, classId) => {
    if (!obj || typeof obj !== 'object') return 0;
    const target = String(classId);
    // A user-class instance (see __classInstance): its chain is the class table,
    // and as a plain object it is also an instance of Object.
    if (__classOf(obj)) {
      let cls = __instanceClassOf(obj);
      while (cls) { if (cls === target) return 1; cls = classParentTable[cls] || null; }
      return target === 'Object' ? 1 : 0;
    }
    // A host object (Error, Array, Map, ...): ask the host constructor of that name.
    const ctor = globalThis[target];
    return typeof ctor === 'function' && obj instanceof ctor ? 1 : 0;
  },
  class_set_parent: (childId, parentId, parentCtorIdx) => {
    classParentTable[String(childId)] = String(parentId);
    if (parentCtorIdx !== undefined) classCtorSlotTable[String(parentId)] = parentCtorIdx | 0;
  },
  // `super[key]` in an instance method of `cls`, with the receiver as `this`.
  class_super_get: (obj, cls, mname) => __superGet({ __classHome__: String(cls), isStatic: false }, mname, obj),
  // Calls what class_super_get read, after the arguments were evaluated. A compiled
  // method gets its arguments as Perry values; a non-callable throws, as in JS.
  class_super_call: (fn, obj, mname, args) => {
    if (__classMethodFns.has(fn)) return __reflectApply(fn, obj, args);
    if (typeof fn === 'function') return __callHostFunction(fn, args, obj);
    if (fn && typeof fn === 'object' && typeof fn.funcIdx !== 'undefined') return __callClosureMethod(fn, obj, args);
    throw new TypeError(`(intermediate value)${mname === undefined ? '' : '.' + String(mname)} is not a function`);
  },

  // JSON — args are plain JS values
  json_parse: (str) => { try { return JSON.parse(String(str)); } catch (e) { if (tryDepth > 0) currentException = e; return undefined; } },
  // A closure value is omitted as a function is, through a `toJSON` its prototype has
  // only meanwhile; a replacer function gets the closure itself.
  json_stringify: (val, replacer, space) => {
    const host = __hostAccessor(replacer);
    const replace = typeof host === 'function' ? function (...args) {
      const result = __reflectApply(host, this, args);
      return __isPerryClosure(result) ? undefined : result;
    } : host;
    const proto = __PerryClosure.prototype;
    const outer = Object.getOwnPropertyDescriptor(proto, 'toJSON');
    if (typeof replace === 'function') delete proto.toJSON;
    else __defineHidden(proto, 'toJSON', function () { return __isPerryClosure(this) ? undefined : this; });
    try {
      return JSON.stringify(val, replace, space);
    } finally {
      if (outer) Object.defineProperty(proto, 'toJSON', outer);
      else delete proto.toJSON;
    }
  },

  // Map — args are plain JS values (m is the Map object itself)
  map_new: () => new Map(),
  map_set: (m, key, value) => { if (m instanceof Map) m.set(key, value); },
  map_get: (m, key) => { if (!(m instanceof Map)) return undefined; return m.get(key); },
  map_has: (m, key) => (m instanceof Map && m.has(key)) ? 1 : 0,
  map_delete: (m, key) => { if (m instanceof Map) m.delete(key); },
  map_size: (m) => (m instanceof Map) ? m.size : 0,
  map_clear: (m) => { if (m instanceof Map) m.clear(); },
  map_entries: (m) => (m instanceof Map) ? [...m.entries()] : [],
  map_keys: (m) => (m instanceof Map) ? [...m.keys()] : [],
  map_values: (m) => (m instanceof Map) ? [...m.values()] : [],

  // Set — args are plain JS values (s is the Set object itself)
  set_new: () => new Set(),
  set_new_from_array: (iterable) => new Set(iterable),
  set_add: (s, value) => { if (s instanceof Set) s.add(value); },
  set_has: (s, value) => (s instanceof Set && s.has(value)) ? 1 : 0,
  set_delete: (s, value) => { if (s instanceof Set) s.delete(value); },
  set_size: (s) => (s instanceof Set) ? s.size : 0,
  set_clear: (s) => { if (s instanceof Set) s.clear(); },
  set_values: (s) => (s instanceof Set) ? [...s.values()] : [],

  // WeakRef / FinalizationRegistry are the host's; a Perry closure cleanup callback is
  // wrapped so the host can call it.
  weakref_new: (target) => new WeakRef(target),
  weakref_deref: (ref) => __reflectApply(WeakRef.prototype.deref, ref, []),
  finreg_new: (cb) => {
    const call = __arrayCallback(cb);
    return new FinalizationRegistry(call ? (held) => { call(__jsValueToBits(held)); } : cb);
  },
  finreg_register: (reg, target, held, token) =>
    __reflectApply(FinalizationRegistry.prototype.register, reg, [target, held, token]),
  finreg_unregister: (reg, token) => __reflectApply(FinalizationRegistry.prototype.unregister, reg, [token]),
  // The Set/Map `for...of` fast path steps `slot = cursor_next(coll, slot + 1, ep)`,
  // then `ep = compaction_epoch(coll)`, and reads the entry with `*_at(coll, slot)`;
  // -1 ends the loop. A host collection has no slots, so each loop owns a live iterator:
  // `ep` carries its id (0 before the first step) and the slot is that same id, so a
  // nested loop over the same collection cannot move it, and entries added or deleted
  // mid-loop behave as in a host loop.
  // The emitters release a loop's cursor around it (`cursor_release`): a loop that
  // ends by `break`, `return` or `throw` still holds it, so its iterator is closed.
  collection_cursor_next: (coll, _slot, ep) => {
    __collectionCursorLast = 0;
    if (!(coll instanceof Set || coll instanceof Map)) return -1;
    let loops = __collectionCursors.get(coll);
    if (!loops) __collectionCursors.set(coll, (loops = new Map()));
    let id = ep;
    let cur = loops.get(id);
    if (!cur) {
      id = ++__collectionCursorSeq;
      const iter = coll[Symbol.iterator]();
      cur = { iter, next: iter.next, value: undefined };
      loops.set(id, cur);
    }
    // A step that throws ends the loop without closing the iterator, as a host loop does.
    // User code in `next` may step another loop, so only a successful step publishes `id`.
    try {
      const step = __reflectApply(cur.next, cur.iter, []);
      if (Object(step) !== step) throw new TypeError('Iterator result is not an object');
      if (step.done) {
        loops.delete(id);
        __collectionCursorLast = 0;
        return -1;
      }
      cur.value = step.value;
    } catch (error) {
      loops.delete(id);
      __collectionCursorLast = 0;
      throw error;
    }
    __collectionCursorLast = id;
    return id;
  },
  // Read right after `cursor_next`: the id of the loop it stepped.
  collection_cursor_epoch: () => __collectionCursorLast,
  // After a `throw` (`threw`), the body's error wins over any from closing (IteratorClose).
  collection_cursor_release: (coll, ep, threw) => {
    const loops = __collectionCursors.get(coll);
    const cur = loops && loops.get(ep);
    if (!cur) return;
    loops.delete(ep);
    try {
      const close = cur.iter.return;
      if (close == null) return;
      const result = __reflectApply(close, cur.iter, []);
      if (Object(result) !== result) throw new TypeError('Iterator result is not an object');
    } catch (error) {
      if (!threw) throw error;
    }
  },
  set_value_at: (s, slot) => __collectionCursorValue(s, slot),
  map_entry_key_at: (m, slot) => (__collectionCursorValue(m, slot) || [])[0],
  map_entry_value_at: (m, slot) => (__collectionCursorValue(m, slot) || [])[1],

  // Date — arg is a plain JS value (the Date object itself once created)
  date_new: () => new Date(),
  date_new_val: (...args) => new Date(...args),
  date_now: () => Date.now(),
  date_parse: (s) => Date.parse(String(s)),
  date_utc: (...args) => Date.UTC(...args.map(Number)),
  date_get_time: (d) => (d instanceof Date) ? d.getTime() : 0,
  date_value_of: (d) => (d instanceof Date) ? d.valueOf() : 0,
  date_to_iso_string: (d) => { if (!(d instanceof Date)) return undefined; return d.toISOString(); },
  date_to_date_string: (d) => (d instanceof Date) ? d.toDateString() : '',
  date_to_time_string: (d) => (d instanceof Date) ? d.toTimeString() : '',
  date_to_locale_string: (d) => (d instanceof Date) ? d.toLocaleString() : '',
  date_to_locale_date_string: (d) => (d instanceof Date) ? d.toLocaleDateString() : '',
  date_to_locale_time_string: (d) => (d instanceof Date) ? d.toLocaleTimeString() : '',
  date_to_json: (d) => (d instanceof Date) ? d.toJSON() : null,
  date_to_utc_string: (d) => __reflectApply(Date.prototype.toUTCString, d, []),
  date_get_full_year: (d) => (d instanceof Date) ? d.getFullYear() : 0,
  date_get_month: (d) => (d instanceof Date) ? d.getMonth() : 0,
  date_get_date: (d) => (d instanceof Date) ? d.getDate() : 0,
  date_get_day: (d) => (d instanceof Date) ? d.getDay() : 0,
  date_get_hours: (d) => (d instanceof Date) ? d.getHours() : 0,
  date_get_minutes: (d) => (d instanceof Date) ? d.getMinutes() : 0,
  date_get_seconds: (d) => (d instanceof Date) ? d.getSeconds() : 0,
  date_get_milliseconds: (d) => (d instanceof Date) ? d.getMilliseconds() : 0,
  date_get_utc_full_year: (d) => (d instanceof Date) ? d.getUTCFullYear() : 0,
  date_get_utc_month: (d) => (d instanceof Date) ? d.getUTCMonth() : 0,
  date_get_utc_date: (d) => (d instanceof Date) ? d.getUTCDate() : 0,
  date_get_utc_day: (d) => (d instanceof Date) ? d.getUTCDay() : 0,
  date_get_utc_hours: (d) => (d instanceof Date) ? d.getUTCHours() : 0,
  date_get_utc_minutes: (d) => (d instanceof Date) ? d.getUTCMinutes() : 0,
  date_get_utc_seconds: (d) => (d instanceof Date) ? d.getUTCSeconds() : 0,
  date_get_utc_milliseconds: (d) => (d instanceof Date) ? d.getUTCMilliseconds() : 0,
  date_get_timezone_offset: (d) => (d instanceof Date) ? d.getTimezoneOffset() : 0,
  // A setter takes every argument the call passed and a non-Date receiver throws, as
  // the host's own setter does.
  date_set_utc_full_year: (d, ...v) => __reflectApply(Date.prototype.setUTCFullYear, d, v),
  date_set_utc_month: (d, ...v) => __reflectApply(Date.prototype.setUTCMonth, d, v),
  date_set_utc_date: (d, ...v) => __reflectApply(Date.prototype.setUTCDate, d, v),
  date_set_utc_hours: (d, ...v) => __reflectApply(Date.prototype.setUTCHours, d, v),
  date_set_utc_minutes: (d, ...v) => __reflectApply(Date.prototype.setUTCMinutes, d, v),
  date_set_utc_seconds: (d, ...v) => __reflectApply(Date.prototype.setUTCSeconds, d, v),
  date_set_utc_milliseconds: (d, ...v) => __reflectApply(Date.prototype.setUTCMilliseconds, d, v),
  date_set_full_year: (d, ...v) => __reflectApply(Date.prototype.setFullYear, d, v),
  date_set_month: (d, ...v) => __reflectApply(Date.prototype.setMonth, d, v),
  date_set_date: (d, ...v) => __reflectApply(Date.prototype.setDate, d, v),
  date_set_hours: (d, ...v) => __reflectApply(Date.prototype.setHours, d, v),
  date_set_minutes: (d, ...v) => __reflectApply(Date.prototype.setMinutes, d, v),
  date_set_seconds: (d, ...v) => __reflectApply(Date.prototype.setSeconds, d, v),
  date_set_milliseconds: (d, ...v) => __reflectApply(Date.prototype.setMilliseconds, d, v),
  date_set_time: (d, ...v) => __reflectApply(Date.prototype.setTime, d, v),

  // Error — args are plain JS values
  error_new: (msg) => new Error(msg === undefined ? undefined : String(msg)),
  error_new_kind: (kind, msg) =>
    new ([Error, TypeError, RangeError, ReferenceError, SyntaxError][kind] || Error)(msg === undefined ? undefined : String(msg)),
  error_message: (e) => (e instanceof Error) ? e.message : '',
  // `super(...args)`: the parent's compiled constructor at table slot `ctorIdx` runs
  // on `self` with `args`, then the parent's captures `caps`.
  super_call_spread: (self, ctorIdx, args, caps) => {
    const impl = wasmInstance.exports.__indirect_function_table.get(ctorIdx | 0);
    __invokeConstructor(impl, caps.length, __jsValueToBits(self), ...[...args, ...caps].map(__jsValueToBits));
    return undefined;
  },
  // `super(msg)` in a class extending a built-in Error: the instance is a plain
  // object (see __classInstance), so it takes the message the Error constructor would
  // give it, non-enumerable as on a real Error. Returns the instance.
  error_super_init: (obj, msg) => {
    if (!obj || typeof obj !== 'object') return obj;
    Object.defineProperty(obj, 'message', {
      value: msg === undefined ? '' : String(msg), writable: true, configurable: true, enumerable: false,
    });
    return obj;
  },

  global_receiver: () => __hostGlobal,
  global_property: (name) => __hostGlobal[name],

  // RegExp — args are plain JS values
  regexp_new: (pattern, flags) => { try { return new RegExp(String(pattern), String(flags)); } catch (e) { if (tryDepth > 0) currentException = e; return undefined; } },
  regexp_test: (re, str) => { if (!(re instanceof RegExp)) return 0; return re.test(String(str)) ? 1 : 0; },

  // Globals — args are plain JS values
  number_coerce: (val) => Number(val),
  is_nan: (val) => Number.isNaN(val) ? 1 : 0,
  is_finite: (val) => Number.isFinite(val) ? 1 : 0,
  number_is_integer: (val) => Number.isInteger(val) ? 1 : 0,
  number_is_safe_integer: (val) => Number.isSafeInteger(val) ? 1 : 0,
  global_is_nan: (val) => isNaN(val) ? 1 : 0,
  global_is_finite: (val) => isFinite(val) ? 1 : 0,
  // A malformed sequence throws URIError, which mem_call routes to an enclosing try.
  encode_uri: (val) => encodeURI(val),
  decode_uri: (val) => decodeURI(val),
  encode_uri_component: (val) => encodeURIComponent(val),
  decode_uri_component: (val) => decodeURIComponent(val),

  // Try/Catch — args are plain JS values
  try_start: () => { tryDepth++; },
  try_end: () => { if (tryDepth > 0) tryDepth--; },
  throw_value: (val) => { currentException = val; },
  propagate_exception: (callbackBoundary = false) => {
    if ((callbackBoundary || tryDepth === 0) && currentException !== NO_EXCEPTION) {
      const error = currentException;
      currentException = NO_EXCEPTION;
      throw error;
    }
  },
  has_exception: () => currentException !== NO_EXCEPTION ? 1 : 0,
  get_exception: () => { const e = currentException; currentException = NO_EXCEPTION; return e !== NO_EXCEPTION ? e : undefined; },

  // URL — args are plain JS values (u is the URL object itself)
  url_parse: (urlStr) => { try { return new URL(String(urlStr)); } catch (e) { if (tryDepth > 0) currentException = e; return undefined; } },
  url_get_href: (u) => (u instanceof URL) ? u.href : undefined,
  url_get_pathname: (u) => (u instanceof URL) ? u.pathname : undefined,
  url_get_hostname: (u) => (u instanceof URL) ? u.hostname : undefined,
  url_get_port: (u) => (u instanceof URL) ? u.port : undefined,
  url_get_search: (u) => (u instanceof URL) ? u.search : undefined,
  url_get_hash: (u) => (u instanceof URL) ? u.hash : undefined,
  url_get_origin: (u) => (u instanceof URL) ? u.origin : undefined,
  url_get_protocol: (u) => (u instanceof URL) ? u.protocol : undefined,
  url_get_search_params: (u) => (u instanceof URL) ? u.searchParams : undefined,
  searchparams_get: (sp, key) => { if (!sp || typeof sp.get !== 'function') return null; const v = sp.get(String(key)); return v === null ? null : v; },
  searchparams_has: (sp, key) => (sp && typeof sp.has === 'function' && sp.has(String(key))) ? 1 : 0,
  searchparams_set: (sp, key, val) => { if (sp && typeof sp.set === 'function') sp.set(String(key), String(val)); },
  searchparams_append: (sp, key, val) => { if (sp && typeof sp.append === 'function') sp.append(String(key), String(val)); },
  searchparams_delete: (sp, key) => { if (sp && typeof sp.delete === 'function') sp.delete(String(key)); },
  searchparams_to_string: (sp) => sp ? sp.toString() : '',

  // Crypto — args are plain JS values
  crypto_random_uuid: () => crypto.randomUUID(),
  // Web Crypto has no `randomUUIDv7`: an RFC 9562 version-7 UUID is the 48-bit Unix
  // millisecond time, then random bits under the version and variant fields.
  crypto_random_uuidv7: () => {
    const b = crypto.getRandomValues(new Uint8Array(16));
    let ms = Date.now();
    for (let i = 5; i >= 0; i--, ms = Math.floor(ms / 256)) b[i] = ms % 256;
    b[6] = (b[6] & 0x0f) | 0x70;
    b[8] = (b[8] & 0x3f) | 0x80;
    const h = Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');
    return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
  },
  crypto_random_bytes: (n) => crypto.getRandomValues(new Uint8Array(n)),
  crypto_sha256: (data) => {
    const str = String(data);
    const p = (typeof crypto !== 'undefined' && crypto.subtle)
      ? crypto.subtle.digest('SHA-256', new TextEncoder().encode(str))
          .then(buf => [...new Uint8Array(buf)].map(b => b.toString(16).padStart(2, '0')).join(''))
      : Promise.resolve(undefined);
    return p;
  },
  crypto_md5: () => undefined,

  // Path — `__nodePath`; the web target's `path` is the posix one.
  // The module as a value: `const w = path.win32`, `path.join.apply(...)`, a default import.
  path_module: () => __nodePath,
  path_win32_module: () => __nodePath.win32,
  path_module_export: (module, name) => {
    const exports = module.replace(/^node:/, '') === 'path/win32' ? __nodePath.win32 : __nodePath;
    return name === 'default' ? exports : exports[name];
  },
  // `import * as path` observed as an object: Node's ESM namespace view, created once.
  path_namespace: () => (__nodePathNamespaces.posix ??= __esmNamespace(__nodePath)),
  path_win32_namespace: () => (__nodePathNamespaces.win32 ??= __esmNamespace(__nodePath.win32)),
  path_sep: () => __nodePath.sep,
  path_delimiter: () => __nodePath.delimiter,
  path_join: (...parts) => __nodePath.join(...parts),
  path_dirname: (p) => __nodePath.dirname(p),
  path_basename: (p, ext) => __nodePath.basename(p, ext),
  path_extname: (p) => __nodePath.extname(p),
  path_resolve: (...parts) => __nodePath.resolve(...parts),
  // `join` and `resolve` take every operand of the call (`path_operands` in
  // `emit/expr/url_process_path.rs`); a `resolve` step outside one is resolved alone.
  path_resolve_join: (a, b) => __nodePath.resolve(a, b),
  path_is_absolute: (p) => __nodePath.isAbsolute(p),
  path_normalize: (p) => __nodePath.normalize(p),
  path_relative: (from, to) => __nodePath.relative(from, to),
  path_parse: (p) => __nodePath.parse(p),
  path_format: (o) => __nodePath.format(o),
  path_to_namespaced_path: (p) => __nodePath.toNamespacedPath(p),
  path_matches_glob: (p, pattern) => __nodePath.matchesGlob(p, pattern),
  path_win32_join: (...parts) => __nodePath.win32.join(...parts),
  path_win32_dirname: (p) => __nodePath.win32.dirname(p),
  path_win32_basename: (p) => __nodePath.win32.basename(p),
  path_win32_basename_ext: (p, ext) => __nodePath.win32.basename(p, ext),
  path_win32_extname: (p) => __nodePath.win32.extname(p),
  path_win32_is_absolute: (p) => __nodePath.win32.isAbsolute(p),
  path_win32_normalize: (p) => __nodePath.win32.normalize(p),
  path_win32_parse: (p) => __nodePath.win32.parse(p),
  path_win32_format: (o) => __nodePath.win32.format(o),
  path_win32_relative: (from, to) => __nodePath.win32.relative(from, to),
  path_win32_resolve: (...parts) => __nodePath.win32.resolve(...parts),
  path_win32_resolve_join: (a, b) => __nodePath.win32.resolve(a, b),
  path_win32_to_namespaced_path: (p) => __nodePath.win32.toNamespacedPath(p),
  path_win32_matches_glob: (p, pattern) => __nodePath.win32.matchesGlob(p, pattern),

  // Process/OS — return plain JS values
  os_platform: () => 'wasm',
  process_argv: () => [],
  process_cwd: () => '/',

  // Buffer/Uint8Array — args are plain JS values (buf is the Uint8Array itself)
  buffer_alloc: (size) => new Uint8Array(size),
  buffer_from_string: (str, encoding) => new TextEncoder().encode(String(str)),
  buffer_to_string: (buf, encoding) => { if (!buf || !(buf instanceof Uint8Array)) return ''; return new TextDecoder().decode(buf); },
  buffer_get: (buf, idx) => (buf instanceof Uint8Array) ? buf[idx] : 0,
  buffer_set: (buf, idx, val) => { if (buf instanceof Uint8Array) buf[idx] = val; },
  buffer_length: (buf) => (buf instanceof Uint8Array) ? buf.length : 0,
  buffer_slice: (buf, start, end) => { if (!(buf instanceof Uint8Array)) return new Uint8Array(0); return buf.slice(start, end === undefined ? undefined : end); },
  buffer_concat: (arr) => {
    if (!Array.isArray(arr)) return new Uint8Array(0);
    const bufs = arr.map(v => (v instanceof Uint8Array) ? v : new Uint8Array(0));
    const total = bufs.reduce((s, b) => s + b.length, 0);
    const result = new Uint8Array(total); let offset = 0;
    bufs.forEach(b => { result.set(b, offset); offset += b.length; });
    return result;
  },
  uint8array_new: (size) => new Uint8Array(size),
  uint8array_from: (val) => Uint8Array.from(val),
  uint8array_length: (buf) => (buf instanceof Uint8Array) ? buf.length : 0,
  uint8array_get: (buf, idx) => (buf instanceof Uint8Array) ? buf[idx] : 0,
  uint8array_set: (buf, idx, val) => { if (buf instanceof Uint8Array) buf[idx] = val; },

  // Timers — closure arg is the closure object itself (decoded from POINTER_TAG)
  // Captures are already BigInt from closure_set_capture.
  // A host function (a bound one) is the host's own callback.
  set_timeout: (closure, delay) => {
    if (typeof closure === 'function') return setTimeout(closure, delay);
    if (!closure || typeof closure.funcIdx === 'undefined' || !wasmInstance) return 0;
    return setTimeout(() => { const fn = wasmInstance.exports.__indirect_function_table?.get(closure.funcIdx | 0); if (fn) fn(...__padBigintArgs(fn, 0, [...closure.captures])); }, delay);
  },
  set_interval: (closure, delay) => {
    if (typeof closure === 'function') return setInterval(closure, delay);
    if (!closure || typeof closure.funcIdx === 'undefined' || !wasmInstance) return 0;
    return setInterval(() => { const fn = wasmInstance.exports.__indirect_function_table?.get(closure.funcIdx | 0); if (fn) fn(...__padBigintArgs(fn, 0, [...closure.captures])); }, delay);
  },
  clear_timeout: (id) => { clearTimeout(id); },
  clear_interval: (id) => { clearInterval(id); },

  // Response — args are plain JS values (r is the Response object itself)
  response_status: (r) => (r && typeof r.status === 'number') ? r.status : 0,
  response_ok: (r) => (r && r.ok) ? 1 : 0,
  response_headers_get: (r, name) => {
    if (!r || !r.headers) return null;
    const v = r.headers.get(String(name));
    return v === null ? null : v;
  },
  response_url: (r) => (r && typeof r.url === 'string') ? r.url : undefined,

  // Buffer extras — args are plain JS values (src/tgt are Uint8Array objects)
  buffer_copy: (src, tgt, targetStart, sourceStart, sourceEnd) => {
    if (!(src instanceof Uint8Array) || !(tgt instanceof Uint8Array)) return 0;
    const ts = targetStart === undefined ? 0 : targetStart;
    const ss = sourceStart === undefined ? 0 : sourceStart;
    const se = sourceEnd === undefined ? src.length : sourceEnd;
    let copied = 0;
    for (let i = ss; i < se && (ts + copied) < tgt.length; i++) { tgt[ts + copied] = src[i]; copied++; }
    return copied;
  },
  buffer_write: (buf, str, offset, encoding) => {
    if (!(buf instanceof Uint8Array)) return 0;
    const encoded = new TextEncoder().encode(String(str));
    const off = offset === undefined ? 0 : offset; let written = 0;
    for (let i = 0; i < encoded.length && (off + i) < buf.length; i++) { buf[off + i] = encoded[i]; written++; }
    return written;
  },
  buffer_equals: (a, b) => { if (!(a instanceof Uint8Array) || !(b instanceof Uint8Array) || a.length !== b.length) return 0; for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return 0; return 1; },
  buffer_is_buffer: (val) => (val instanceof Uint8Array || (val && val.constructor && val.constructor.name === 'Buffer')) ? 1 : 0,
  buffer_byte_length: (val) => { if (typeof val === 'string') return new TextEncoder().encode(val).length; if (val instanceof Uint8Array) return val.length; return 0; },

  // Fetch/Promise — args are plain JS values
  fetch_url: (urlStr) => fetch(String(urlStr)),
  fetch_with_options: (urlStr, methodVal, bodyVal, headersVal, redirectVal) => {
    const url = String(urlStr); const opts = {};
    if (methodVal !== undefined) opts.method = String(methodVal);
    if (bodyVal !== undefined) opts.body = String(bodyVal);
    if (headersVal && typeof headersVal === 'object') opts.headers = headersVal;
    if (redirectVal !== undefined) opts.redirect = String(redirectVal);
    return fetch(url, opts);
  },
  response_json: (resp) => { if (!resp || typeof resp.json !== 'function') return undefined; return resp.json(); },
  response_text: (resp) => { if (!resp || typeof resp.text !== 'function') return undefined; return resp.text(); },
  promise_new: () => { let resolve; const p = new Promise(r => { resolve = r; }); p.__resolve = resolve; return p; },
  promise_resolve: (p, value) => { if (p && p.__resolve) p.__resolve(value); },
  promise_then: (p, closure) => {
    if (!p || !(p instanceof Promise)) return p;
    const newP = p.then(val => {
      if (closure && typeof closure.funcIdx !== 'undefined' && wasmInstance) {
        const fn = wasmInstance.exports.__indirect_function_table?.get(closure.funcIdx | 0);
        if (fn) return __bitsToJsValue(fn(...__padBigintArgs(fn, 0, [...closure.captures, __jsValueToBits(val)])));
      }
      return val;
    });
    return newP;
  },
  await_promise: (val) => val,

  // === perry/thread — Web Worker parallelism ===
  thread_parallel_map: (array, closure) => {
    if (!Array.isArray(array)) return [];
    return __threadPool.map(array, closure);
  },
  thread_parallel_filter: (array, closure) => {
    if (!Array.isArray(array)) return [];
    return __threadPool.filter(array, closure);
  },
  thread_spawn: (closure) => {
    return __threadPool.spawn(closure);
  },
};

// --- perry/thread Worker Pool ---
// Manages a pool of Web Workers that each instantiate the WASM module.
// Workers call compiled WASM functions via the indirect function table.
const __threadPool = (() => {
  const MIN_PARALLEL_SIZE = 1024;
  let workers = null;
  let wasmBinary = null;

  // Minimal runtime bridge for workers — they need NaN-boxing, string table, handle store
  const WORKER_BOOTSTRAP = `
"use strict";
const TAG_UNDEFINED = 0x7FFC0000_00000001n;
const TAG_NULL      = 0x7FFC0000_00000002n;
const TAG_FALSE     = 0x7FFC0000_00000003n;
const TAG_TRUE      = 0x7FFC0000_00000004n;
const STRING_TAG    = 0x7FFFn;
const POINTER_TAG   = 0x7FFDn;
const INT32_TAG     = 0x7FFEn;
const _convBuf = new ArrayBuffer(8);
const _f64 = new Float64Array(_convBuf);
const _u64 = new BigUint64Array(_convBuf);
function f64ToU64(f) { _f64[0] = f; return _u64[0]; }
function u64ToF64(u) { _u64[0] = u; return _f64[0]; }

const stringTable = [];
const handleStore = new Map();
let nextHandleId = 1;
const objectHandles = new WeakMap();
function allocHandle(obj) {
  const reference = obj !== null && (typeof obj === 'object' || typeof obj === 'function');
  if (reference && objectHandles.has(obj)) return objectHandles.get(obj);
  const id = nextHandleId++;
  if (reference) objectHandles.set(obj, id);
  handleStore.set(id, obj);
  return id;
}

function __bitsToJsValue(bits) {
  if (bits === TAG_UNDEFINED) return undefined;
  if (bits === TAG_NULL) return null;
  if (bits === TAG_TRUE) return true;
  if (bits === TAG_FALSE) return false;
  const tag = bits >> 48n;
  if (tag === STRING_TAG) return stringTable[Number(bits & 0xFFFFFFFFn)];
  if (tag === POINTER_TAG) return handleStore.get(Number(bits & 0xFFFFFFFFn));
  if (tag === INT32_TAG) return Number(BigInt.asIntN(32, bits & 0xFFFFFFFFn));
  _u64[0] = bits; return _f64[0];
}
function __jsValueToBits(v) {
  if (v === undefined) return TAG_UNDEFINED;
  if (v === null) return TAG_NULL;
  if (v === true) return TAG_TRUE;
  if (v === false) return TAG_FALSE;
  if (typeof v === "number") { _f64[0] = v; return _u64[0]; }
  if (typeof v === "string") {
    const id = stringTable.length; stringTable.push(v);
    return (STRING_TAG << 48n) | BigInt(id);
  }
  if (Array.isArray(v)) {
    const id = allocHandle(v);
    return (POINTER_TAG << 48n) | BigInt(id);
  }
  if (typeof v === "object") {
    const id = allocHandle(v);
    return (POINTER_TAG << 48n) | BigInt(id);
  }
  _f64[0] = Number(v); return _u64[0];
}

let wasmInst = null;
let wasmMem = null;

self.onmessage = async function(e) {
  const msg = e.data;
  try {
    if (msg.type === "init") {
      // Build minimal imports for the WASM module
      const nan_temp = { value: 0x10000 };
      const imports = { rt: {} };
      // String init — workers need this for __init_strings
      imports.rt.string_new = (offset, len) => {
        const bytes = new Uint8Array(wasmMem.buffer, offset, len);
        stringTable.push(new TextDecoder().decode(bytes));
      };
      // Stubs for other imports — workers only call user functions via indirect table
      const noop = () => 0;
      const noopVoid = () => {};
      // Create a Proxy to provide stubs for any import the WASM module needs
      imports.rt = new Proxy(imports.rt, {
        get(target, prop) {
          if (prop in target) return target[prop];
          return noop;
        }
      });
      const module = await WebAssembly.compile(msg.binary);
      const instance = await WebAssembly.instantiate(module, imports);
      wasmInst = instance;
      wasmMem = instance.exports.memory;
      // Initialize string table
      if (instance.exports.__init_strings) instance.exports.__init_strings();
      self.postMessage({ type: "ready" });
      return;
    }

    if (!wasmInst) { self.postMessage({ type: "error", message: "Worker not initialized" }); return; }

    const table = wasmInst.exports.__indirect_function_table;
    const fn = table.get(msg.funcIdx | 0);
    if (!fn) { self.postMessage({ type: "error", message: "Function not found at index " + msg.funcIdx }); return; }

    const captures = (msg.captures || []).map(c => __jsValueToBits(c));
    // A rest parameter's exported slot counts the captures; the arguments from it on become one array.
    const rest = wasmInst.exports["__wasm_rest_" + fn.name];
    const call = (...args) => {
      if (rest) {
        while (args.length < rest.value) args.push(TAG_UNDEFINED);
        args.push(__jsValueToBits(args.splice(rest.value).map(__bitsToJsValue)));
      }
      while (args.length < fn.length) args.push(TAG_UNDEFINED);
      return fn(...args);
    };

    if (msg.type === "map") {
      const results = [];
      for (let i = 0; i < msg.chunk.length; i++) {
        const argBits = __jsValueToBits(msg.chunk[i]);
        const resultBits = call(...captures, argBits);
        results.push(__bitsToJsValue(resultBits));
      }
      self.postMessage({ type: "result", data: results });
    } else if (msg.type === "filter") {
      const filtered = [];
      for (let i = 0; i < msg.chunk.length; i++) {
        const argBits = __jsValueToBits(msg.chunk[i]);
        const resultBits = call(...captures, argBits);
        const jsResult = __bitsToJsValue(resultBits);
        // Truthy check matching Perry semantics
        if (jsResult !== undefined && jsResult !== null && jsResult !== false && jsResult !== 0 && jsResult !== "") {
          filtered.push(msg.chunk[i]);
        }
      }
      self.postMessage({ type: "result", data: filtered });
    } else if (msg.type === "exec") {
      const resultBits = call(...captures);
      self.postMessage({ type: "result", data: __bitsToJsValue(resultBits) });
    }
  } catch (err) {
    self.postMessage({ type: "error", message: String(err), stack: err && err.stack });
  }
};
`;

  function getConcurrency() {
    return (typeof navigator !== 'undefined' && navigator.hardwareConcurrency) || 4;
  }

  function getWasmBinary() {
    if (wasmBinary) return wasmBinary;
    // Decode the base64 WASM that's stored on window by the HTML wrapper
    const b64 = (typeof window !== 'undefined' && window.__perryWasmB64) || null;
    if (!b64) return null;
    const raw = atob(b64);
    const bytes = new Uint8Array(raw.length);
    for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
    wasmBinary = bytes.buffer;
    return wasmBinary;
  }

  function ensureWorkers(count) {
    if (workers && workers.length >= count) return workers;
    const binary = getWasmBinary();
    if (!binary) return null;

    const blob = new Blob([WORKER_BOOTSTRAP], { type: 'text/javascript' });
    const url = URL.createObjectURL(blob);

    workers = workers || [];
    const initPromises = [];
    while (workers.length < count) {
      const w = new Worker(url);
      const ready = new Promise((resolve, reject) => {
        const handler = (e) => {
          w.removeEventListener('message', handler);
          if (e.data.type === 'ready') resolve();
          else reject(new Error(e.data.message || 'Worker init failed'));
        };
        w.addEventListener('message', handler);
      });
      w.postMessage({ type: 'init', binary });
      workers.push({ worker: w, ready });
      initPromises.push(ready);
    }
    return workers;
  }

  function dispatchToWorker(w, msg) {
    return new Promise((resolve, reject) => {
      const handler = (e) => {
        w.worker.removeEventListener('message', handler);
        if (e.data.type === 'error') reject(new Error(e.data.message));
        else resolve(e.data.data);
      };
      w.worker.addEventListener('message', handler);
      w.worker.postMessage(msg);
    });
  }

  // Convert a closure object { funcIdx, captures } to plain JS captures for the worker
  function serializeClosure(closure) {
    if (!closure || typeof closure !== 'object') return { funcIdx: 0, captures: [] };
    const captures = (closure.captures || []).map(c => {
      // captures are BigInt (NaN-boxed i64) — convert to plain JS values
      return __bitsToJsValue(typeof c === 'bigint' ? c : BigInt(c || 0));
    });
    return { funcIdx: closure.funcIdx | 0, captures };
  }

  // Sequential fallback — runs on main thread, no workers
  function mapSequential(array, closure) {
    const table = wasmInstance?.exports?.__indirect_function_table;
    if (!table) return array;
    const fn = table.get(closure.funcIdx | 0);
    if (!fn) return array;
    const captures = (closure.captures || []);
    const results = [];
    for (let i = 0; i < array.length; i++) {
      const resultBits = fn(...captures, ...__padBigintArgs(fn, captures.length, [__jsValueToBits(array[i])]));
      results.push(__bitsToJsValue(resultBits));
    }
    return results;
  }

  function filterSequential(array, closure) {
    const table = wasmInstance?.exports?.__indirect_function_table;
    if (!table) return array;
    const fn = table.get(closure.funcIdx | 0);
    if (!fn) return array;
    const captures = (closure.captures || []);
    const results = [];
    for (let i = 0; i < array.length; i++) {
      const resultBits = fn(...captures, ...__padBigintArgs(fn, captures.length, [__jsValueToBits(array[i])]));
      const jsResult = __bitsToJsValue(resultBits);
      if (jsResult !== undefined && jsResult !== null && jsResult !== false && jsResult !== 0 && jsResult !== "") {
        results.push(array[i]);
      }
    }
    return results;
  }

  function spawnSequential(closure) {
    const table = wasmInstance?.exports?.__indirect_function_table;
    if (!table) return undefined;
    const fn = table.get(closure.funcIdx | 0);
    if (!fn) return undefined;
    const captures = (closure.captures || []);
    return __bitsToJsValue(fn(...__padBigintArgs(fn, 0, [...captures])));
  }

  return {
    map(array, closure) {
      const concurrency = getConcurrency();
      if (typeof Worker === 'undefined' || array.length < MIN_PARALLEL_SIZE || concurrency <= 1 || !getWasmBinary()) {
        return mapSequential(array, closure);
      }

      const numChunks = __Math.min(concurrency, array.length);
      const ws = ensureWorkers(numChunks);
      if (!ws) return mapSequential(array, closure);

      const { funcIdx, captures } = serializeClosure(closure);
      const chunkSize = __Math.ceil(array.length / numChunks);
      const promises = [];
      for (let i = 0; i < numChunks; i++) {
        const chunk = array.slice(i * chunkSize, (i + 1) * chunkSize);
        if (chunk.length === 0) continue;
        const p = ws[i].ready.then(() =>
          dispatchToWorker(ws[i], { type: 'map', funcIdx, captures, chunk })
        );
        promises.push(p);
      }

      return Promise.all(promises).then(results => {
        const out = [];
        for (const r of results) for (const item of r) out.push(item);
        return out;
      });
    },

    filter(array, closure) {
      const concurrency = getConcurrency();
      if (typeof Worker === 'undefined' || array.length < MIN_PARALLEL_SIZE || concurrency <= 1 || !getWasmBinary()) {
        return filterSequential(array, closure);
      }

      const numChunks = __Math.min(concurrency, array.length);
      const ws = ensureWorkers(numChunks);
      if (!ws) return filterSequential(array, closure);

      const { funcIdx, captures } = serializeClosure(closure);
      const chunkSize = __Math.ceil(array.length / numChunks);
      const promises = [];
      for (let i = 0; i < numChunks; i++) {
        const chunk = array.slice(i * chunkSize, (i + 1) * chunkSize);
        if (chunk.length === 0) continue;
        const p = ws[i].ready.then(() =>
          dispatchToWorker(ws[i], { type: 'filter', funcIdx, captures, chunk })
        );
        promises.push(p);
      }

      return Promise.all(promises).then(results => {
        const out = [];
        for (const r of results) for (const item of r) out.push(item);
        return out;
      });
    },

    spawn(closure) {
      if (typeof Worker === 'undefined' || !getWasmBinary()) {
        return Promise.resolve(spawnSequential(closure));
      }

      const ws = ensureWorkers(1);
      if (!ws) return Promise.resolve(spawnSequential(closure));

      const { funcIdx, captures } = serializeClosure(closure);
      return ws[0].ready.then(() =>
        dispatchToWorker(ws[0], { type: 'exec', funcIdx, captures })
      );
    },
  };
})();

// Exception state for try/catch bridge
let tryDepth = 0;
const NO_EXCEPTION = Symbol('no exception');
let currentException = NO_EXCEPTION;

// ===== Perry UI Runtime (DOM-based, for --target wasm) =====
// Ported from perry-codegen-js/web_runtime.js — maps perry/ui widgets to DOM elements.

const uiHandles = new Map();   // handle_id -> DOM element or state object
const uiStates = new Map();    // handle_id -> { _value, subscribers[] }
let uiNextHandle = 1;
const perryImageCache = new Map();

function uiAlloc(el) {
  const h = uiNextHandle++;
  uiHandles.set(h, el);
  return h;
}
function uiGet(h) { return uiHandles.get(h); }

function __invokeWasmCallback(fn, ...bigintArgs) {
  return __invokeConstructor(fn, 0, ...bigintArgs);
}

// `__invokeWasmCallback` of a constructor whose last `caps` arguments are its class's
// captures.
function __invokeConstructor(fn, caps, ...bigintArgs) {
  const result = fn(...__padBigintArgs(fn, 0, bigintArgs, caps));
  __memDispatch.propagate_exception(true);
  return result;
}

// Accept a boxed handle or decoded closure; extra arguments are plain JS values.
// Convert them once to i64: boxing strings through f64 can erase NaN payloads.
function callWasmClosure(closureVal, ...extraArgs) {
  let closure;
  // A host function (a bound one) takes and returns plain values.
  if (typeof closureVal === 'function') return closureVal(...extraArgs);
  if (typeof closureVal === 'object' && closureVal !== null) {
    // Already a JS closure object (came through toJsValue)
    closure = closureVal;
  } else if (typeof closureVal === 'number') {
    if (isUndefined(closureVal) || isNull(closureVal)) return u64ToF64(TAG_UNDEFINED);
    closure = isPointer(closureVal) ? handleStore.get(getPointerId(closureVal)) : undefined;
  }
  if (!closure) return u64ToF64(TAG_UNDEFINED);
  if (typeof closure === 'function') return fromJsValue(closure(...extraArgs.map(v => typeof v === 'number' ? v : fromJsValue(v))));
  if (typeof closure.funcIdx !== 'undefined' && wasmInstance) {
    const fn = wasmInstance.exports.__indirect_function_table.get(closure.funcIdx | 0);
    // Extra args need to be BigInt (i64) for WASM functions. Captures are already BigInt.
    const wasmArgs = extraArgs.map(v => __jsValueToBits(v));
    if (fn) {
      const captures = closure.captures || [];
      const result = fn(...captures, ...__padBigintArgs(fn, captures.length, wasmArgs));
      return (typeof result === 'bigint') ? __bitsToJsValue(result) : undefined;
    }
  }
  return u64ToF64(TAG_UNDEFINED);
}

// CSS Reset for UI
(function() {
  const s = document.createElement("style");
  s.textContent = `
*, *::before, *::after { box-sizing: border-box; margin: 0; padding: 0; }
html, body { width: 100vw; height: 100vh; overflow: hidden;
  font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Helvetica, Arial, sans-serif; }
#perry-root { display: flex; flex-direction: column; width: 100%; flex: 1 1 0%; min-height: 0; overflow: hidden; }
button { cursor: pointer; padding: 6px 16px; border: 1px solid #ccc; border-radius: 6px; background: transparent; font: inherit; color: inherit; }
button:hover { opacity: 0.85; }
button:active { opacity: 0.7; }
input[type="text"], input[type="tel"], input[type="email"], input[type="number"], input[type="url"], input[type="search"], input[type="password"], select, textarea { padding: 6px 10px; border: 1px solid #ccc; border-radius: 6px; font: inherit; }
input[type="range"] { width: 100%; }
hr { border: none; border-top: 1px solid #ddd; margin: 4px 0; }
fieldset { border: 1px solid #ddd; border-radius: 8px; padding: 12px; }
legend { font-weight: 600; padding: 0 6px; }
details::details-content { display: flex; flex-direction: column; gap: inherit; }
progress { width: 100%; }
  `;
  document.head.appendChild(s);
})();

function uiGetRoot() {
  let r = document.getElementById("perry-root");
  if (!r) { r = document.createElement("div"); r.id = "perry-root"; document.body.appendChild(r); }
  return r;
}

// State system
function uiStateCreate(initial) {
  const h = uiNextHandle++;
  uiStates.set(h, { _value: initial, subscribers: [] });
  return h;
}
function uiStateGet(h) { const s = uiStates.get(h); return s ? s._value : undefined; }
function uiStateSet(h, value) {
  const s = uiStates.get(h);
  if (!s) return;
  s._value = value;
  const subs = s.subscribers.slice();
  for (const sub of subs) { try { sub(value); } catch(e) { console.error("State subscriber error:", e); } }
}

// ---------- Widget creation functions (take JS values, return handle_id) ----------

// #1546: showToast(msg) — bottom-center fade-in/out toast for --target web.
// HarmonyOS routes through `promptAction.showToast` via a runtime drain queue;
// on web the previous behavior was a documented no-op. The implementation here
// stays minimal: one host-managed div, queued messages, default 3s visible.
function perry_ui_show_toast(message) {
  if (typeof document === "undefined") return;
  const msg = (message === null || message === undefined) ? "" : String(message);
  if (!perry_ui_show_toast._q) perry_ui_show_toast._q = [];
  perry_ui_show_toast._q.push(msg);
  if (perry_ui_show_toast._busy) return;
  perry_ui_show_toast._busy = true;
  const drain = () => {
    const next = perry_ui_show_toast._q.shift();
    if (next === undefined) { perry_ui_show_toast._busy = false; return; }
    let el = perry_ui_show_toast._el;
    if (!el) {
      el = document.createElement("div");
      el.setAttribute("data-perry-toast", "");
      el.style.cssText =
        "position:fixed;left:50%;bottom:32px;transform:translateX(-50%);" +
        "background:rgba(28,28,30,0.92);color:#fff;padding:10px 18px;" +
        "border-radius:18px;font:14px -apple-system,system-ui,Segoe UI,Roboto,sans-serif;" +
        "max-width:80vw;box-shadow:0 6px 24px rgba(0,0,0,0.25);" +
        "opacity:0;transition:opacity .18s ease;pointer-events:none;z-index:2147483647;";
      document.body.appendChild(el);
      perry_ui_show_toast._el = el;
    }
    el.textContent = next;
    requestAnimationFrame(() => { el.style.opacity = "1"; });
    setTimeout(() => {
      el.style.opacity = "0";
      setTimeout(drain, 200);
    }, 3000);
  };
  drain();
}

function perry_ui_app_create(titleOrOpts, _width, _height) {
  let title = "Perry App", bodyH;
  if (typeof titleOrOpts === "object" && titleOrOpts !== null) {
    title = titleOrOpts.title || title;
    bodyH = titleOrOpts.body;
  } else { title = titleOrOpts || title; }
  document.title = title;
  // The browser window is the app's window: `width` and `height` are a native
  // window's initial size, and the user resizes that window, so the root fills
  // the viewport instead of drawing a fixed-size box inside it.
  const root = uiGetRoot();
  root.style.width = "100%"; root.style.height = "100%";
  const h = uiAlloc(root);
  if (bodyH !== undefined) { const bodyEl = uiGet(bodyH); if (bodyEl) root.appendChild(bodyEl); }
  return h;
}
function perry_ui_vstack_create(spacing, children) {
  const el = document.createElement("div");
  el.style.display = "flex"; el.style.flexDirection = "column";
  if (spacing) el.style.gap = spacing + "px";
  // A stack starts from its content's size, as a native one does; a sibling with a
  // low hugging priority takes the free space (widgetSetHugging).
  el.style.flex = "1 1 auto"; el.style.minHeight = "0"; el.style.overflow = "auto";
  el._perryStack = true;
  const h = uiAlloc(el);
  if (Array.isArray(children)) { for (var i = 0; i < children.length; i++) { var c = uiGet(children[i]); if (c) { el.appendChild(c); uiStackItem(el, c); } } }
  return h;
}
function perry_ui_hstack_create(spacing, children) {
  const el = document.createElement("div");
  el.style.display = "flex"; el.style.flexDirection = "row"; el.style.alignItems = "center";
  if (spacing) el.style.gap = spacing + "px";
  el._perryStack = true;
  const h = uiAlloc(el);
  if (Array.isArray(children)) { for (var i = 0; i < children.length; i++) { var c = uiGet(children[i]); if (c) { el.appendChild(c); uiStackItem(el, c); } } }
  return h;
}
function perry_ui_zstack_create() {
  const el = document.createElement("div");
  el.style.position = "relative"; el.style.display = "flex"; el.style.flex = "1 1 0%";
  return uiAlloc(el);
}
function perry_ui_text_create(text, id) {
  const el = document.createElement("span");
  el.textContent = (text !== undefined && text !== null) ? String(text) : "";
  const h = uiAlloc(el);
  // Issue #1392 — 2-arg `Text(content, id)` form. The state_desugar pass
  // emits `count.text()` as `Text("<initial>", "__state_N")`; the id string
  // is reused as the keyed-state key, so registering the widget here lets
  // `setText(id, …)` and `__state_set("__state_N", …)` find and re-render it.
  if (typeof id === "string" && id.length > 0) uiTextRegister(h, id);
  return h;
}
function perry_ui_button_create(label, callback) {
  const el = document.createElement("button");
  el.textContent = (typeof label === 'string') ? label : String(label ?? "");
  el._perryCallback = callback;
  el.addEventListener("click", () => { if (el._perryCallback !== undefined) callWasmClosure(el._perryCallback); });
  return uiAlloc(el);
}
function perry_ui_textfield_create(placeholder, callback) {
  const el = document.createElement("input"); el.type = "text";
  el.placeholder = placeholder || "";
  el._perryCallback = callback;
  el.addEventListener("input", () => {
    if (el._perryCallback !== undefined) callWasmClosure(el._perryCallback, el.value);
  });
  return uiAlloc(el);
}
function perry_ui_securefield_create(placeholder, callback) {
  const el = document.createElement("input"); el.type = "password";
  el.placeholder = placeholder || "";
  el._perryCallback = callback;
  el.addEventListener("input", () => {
    if (el._perryCallback !== undefined) callWasmClosure(el._perryCallback, el.value);
  });
  return uiAlloc(el);
}
function perry_ui_toggle_create(label, callback) {
  const wrap = document.createElement("label");
  wrap.style.display = "flex"; wrap.style.alignItems = "center"; wrap.style.gap = "8px";
  const inp = document.createElement("input"); inp.type = "checkbox";
  wrap.appendChild(inp);
  if (label) { const sp = document.createElement("span"); sp.textContent = label; wrap.appendChild(sp); }
  wrap._perryCallback = callback;
  wrap._inp = inp;
  // `Toggle(label, onChange: (value: boolean) => void)`: the callback receives the
  // boolean itself, so `value === true` holds there.
  inp.addEventListener("change", () => {
    if (wrap._perryCallback !== undefined) callWasmClosure(wrap._perryCallback, inp.checked);
  });
  return uiAlloc(wrap);
}
function perry_ui_slider_create(min, max, callback) {
  // Codegen emits 3-arg Slider(min, max, onChange); default initial=min
  const el = document.createElement("input"); el.type = "range";
  el.min = min || 0; el.max = max || 100; el.value = el.min; el.step = "any";
  el._perryCallback = callback;
  el.addEventListener("input", () => {
    if (el._perryCallback !== undefined) callWasmClosure(el._perryCallback, parseFloat(el.value));
  });
  return uiAlloc(el);
}
function perry_ui_scrollview_create() {
  const el = document.createElement("div");
  el.style.overflow = "auto"; el.style.flex = "1 1 0%"; el.style.minHeight = "0";
  return uiAlloc(el);
}
function perry_ui_spacer_create() {
  const el = document.createElement("div"); el.style.flex = "1 1 0%"; return uiAlloc(el);
}
function perry_ui_divider_create() { return uiAlloc(document.createElement("hr")); }
function perry_ui_progressview_create(value) {
  const el = document.createElement("progress");
  if (value !== undefined && value > 0) { el.max = 1; el.value = value; }
  return uiAlloc(el);
}
// perry/ui `Image(url, alt?)`, `Image({url, alt?})` and `Image({systemName})`,
// routed as the native backends route them: to `image_create_url` / `_symbol`.
function perry_ui_image_create(src, alt) {
  if (src && typeof src === "object") {
    if (src.systemName !== undefined) return perry_ui_image_create_symbol(src.systemName);
    return perry_ui_image_create_url(src.url, src.alt);
  }
  return perry_ui_image_create_url(src, alt);
}
function perry_ui_picker_create(callback) {
  const el = document.createElement("select");
  el._perryCallback = callback;
  el.addEventListener("change", () => {
    if (el._perryCallback !== undefined) callWasmClosure(el._perryCallback, el.selectedIndex);
  });
  return uiAlloc(el);
}
// DatePicker: an `<input type="date">`, whose value is already the ISO `yyyy-MM-dd` string
// the native backends report. `year`/`month` are 1-based; out of range defaults to 2026-01.
function __isoDate(year, month, day) {
  const y = (year >= 1 && year <= 9999) ? (year | 0) : 2026;
  const m = (month >= 1 && month <= 12) ? (month | 0) : 1;
  // A date input drops a date that does not exist, so the day stops at the month's last.
  const d = day >= 1 ? __Math.min(day | 0, new Date(Date.UTC(y, m, 0)).getUTCDate()) : 1;
  return String(y).padStart(4, "0") + "-" + String(m).padStart(2, "0") + "-" + String(d).padStart(2, "0");
}
function perry_ui_date_picker_create(year, month, callback) {
  const el = document.createElement("input"); el.type = "date";
  el.value = __isoDate(year, month, 1);
  el._perryCallback = callback;
  el.addEventListener("change", () => {
    if (el._perryCallback !== undefined && el.value) callWasmClosure(el._perryCallback, el.value);
  });
  return uiAlloc(el);
}
function perry_ui_date_picker_set_date(h, year, month, day) {
  const el = uiGet(h); if (el) el.value = __isoDate(year, month, day);
}
function perry_ui_date_picker_get_selected_date(h) {
  const el = uiGet(h); return el ? el.value : undefined;
}
function perry_ui_wheel_picker_create(callback) {
  const el = document.createElement("select");
  el.size = 5;
  el.className = "perry-wheel-picker";
  el.style.overflowY = "auto";
  el.style.scrollSnapType = "y mandatory";
  el._perryCallback = callback;
  el.addEventListener("change", () => {
    if (el._perryCallback !== undefined) callWasmClosure(el._perryCallback, el.selectedIndex);
  });
  return uiAlloc(el);
}
function perry_ui_form_create() {
  const el = document.createElement("fieldset");
  el.style.display = "flex"; el.style.flexDirection = "column"; el.style.gap = "8px";
  return uiAlloc(el);
}
// `Section(title)` or `Section(title, children)`: the children array appends like a
// VStack's, after the legend.
function perry_ui_section_create(title, children) {
  const el = document.createElement("fieldset");
  el.style.display = "flex"; el.style.flexDirection = "column"; el.style.gap = "8px";
  if (title) { const lg = document.createElement("legend"); lg.textContent = title; el.appendChild(lg); el._perryTitle = lg; }
  const h = uiAlloc(el);
  if (Array.isArray(children)) { for (var i = 0; i < children.length; i++) { var c = uiGet(children[i]); if (c) el.appendChild(c); } }
  return h;
}
// Disclosure: a `<details>` whose `<summary>` is the title; children added with
// widgetAddChild show when the reader expands it.
function perry_ui_disclosure_create(title) {
  const el = document.createElement("details");
  const summary = document.createElement("summary");
  summary.textContent = title === undefined ? "" : String(title);
  el.appendChild(summary);
  el._perryTitle = summary;
  el.style.gap = "8px";
  return uiAlloc(el);
}
function perry_ui_navigationstack_create() {
  const el = document.createElement("div");
  el.style.display = "flex"; el.style.flexDirection = "column"; el.style.flex = "1 1 0%";
  el._navStack = [];
  return uiAlloc(el);
}
function perry_ui_canvas_create(width, height) {
  const el = document.createElement("canvas");
  el.width = width || 300; el.height = height || 150;
  el._ctx = el.getContext("2d");
  return uiAlloc(el);
}
// BloomView (issue #2395) — a <canvas> render-surface host for an external GPU
// renderer. The web has no HWND; bloomViewGetHwnd returns the handle id (the
// surrogate the renderer keys off of) or 0 if unknown.
function perry_ui_bloomview_create(width, height) {
  const el = document.createElement("canvas");
  el.width = width || 300; el.height = height || 150;
  return uiAlloc(el);
}
function perry_ui_bloomview_get_hwnd(h) {
  return uiGet(h) ? h : 0;
}
function perry_ui_lazyvstack_create(count, renderClosure) {
  const el = document.createElement("div");
  el.style.display = "flex"; el.style.flexDirection = "column"; el.style.overflow = "auto"; el.style.flex = "1 1 0%";
  el._renderClosure = renderClosure; el._count = count;
  for (let i = 0; i < count; i++) {
    const childVal = callWasmClosure(renderClosure, i);
    const childEl = uiGet(typeof childVal === 'number' ? childVal : 0);
    if (childEl) el.appendChild(childEl);
  }
  return uiAlloc(el);
}
function perry_ui_lazyvstack_update(h, count) {
  const el = uiGet(h); if (!el) return;
  el.innerHTML = ''; el._count = count;
  for (let i = 0; i < count; i++) {
    const childVal = callWasmClosure(el._renderClosure, i);
    const childEl = uiGet(typeof childVal === 'number' ? childVal : 0);
    if (childEl) el.appendChild(childEl);
  }
}
function perry_ui_table_create(rowCount, colCount, renderClosure) {
  const table = document.createElement("table");
  table.style.width = "100%"; table.style.borderCollapse = "collapse";
  table._renderClosure = renderClosure; table._rowCount = rowCount; table._colCount = colCount;
  table._selectedRow = -1;
  const thead = document.createElement("thead"); table.appendChild(thead);
  const headerRow = document.createElement("tr"); thead.appendChild(headerRow);
  for (let c = 0; c < colCount; c++) { const th = document.createElement("th"); th.textContent = "Col " + c; headerRow.appendChild(th); }
  const tbody = document.createElement("tbody"); table.appendChild(tbody);
  __tableRenderRows(table);
  return uiAlloc(table);
}
// Fill a table's tbody with `_rowCount` rows from its render closure; shared by create
// and `tableUpdateRowCount`, which re-renders every row the way lazyvstack_update does.
function __tableRenderRows(table) {
  const tbody = table.querySelector("tbody");
  tbody.innerHTML = '';
  for (let r = 0; r < table._rowCount; r++) {
    const tr = document.createElement("tr"); tr.style.cursor = "pointer";
    tr.addEventListener("click", () => { table._selectedRow = r; if (table._onRowSelect) callWasmClosure(table._onRowSelect, r); });
    for (let c = 0; c < table._colCount; c++) {
      const td = document.createElement("td"); td.style.padding = "4px 8px"; td.style.borderBottom = "1px solid #eee";
      const cellVal = callWasmClosure(table._renderClosure, r, c);
      const cellEl = uiGet(typeof cellVal === 'number' ? cellVal : 0);
      if (cellEl) td.appendChild(cellEl); else td.textContent = String(toJsValue(cellVal) ?? "");
      tr.appendChild(td);
    }
    tbody.appendChild(tr);
  }
}
function perry_ui_table_set_column_header(h, col, title) {
  const t = uiGet(h); if (!t) return; const th = t.querySelector("thead tr")?.children[col]; if (th) th.textContent = title;
}
function perry_ui_table_set_column_width(h, col, width) {
  const t = uiGet(h); if (!t) return; const th = t.querySelector("thead tr")?.children[col]; if (th) th.style.width = width + "px";
}
function perry_ui_table_update_row_count(h, count) {
  const t = uiGet(h); if (!t) return;
  t._rowCount = count | 0;
  if (t._selectedRow >= t._rowCount) t._selectedRow = -1;
  __tableRenderRows(t);
}
function perry_ui_table_set_on_row_select(h, cb) { const t = uiGet(h); if (t) t._onRowSelect = cb; }
function perry_ui_table_get_selected_row(h) { const t = uiGet(h); return t ? t._selectedRow : -1; }
function perry_ui_textarea_create(placeholder, callback) {
  const el = document.createElement("textarea");
  el.placeholder = placeholder || "";
  el._perryCallback = callback;
  el.addEventListener("input", () => {
    if (el._perryCallback !== undefined) callWasmClosure(el._perryCallback, el.value);
  });
  return uiAlloc(el);
}
function perry_ui_textarea_set_string(h, text) { const el = uiGet(h); if (el) el.value = text; }
function perry_ui_textarea_get_string(h) { const el = uiGet(h); return el ? el.value : ""; }

// ---------- Child management ----------
function perry_ui_widget_add_child(parentH, childH) {
  const p = uiGet(parentH), c = uiGet(childH);
  if (p && c) { p.appendChild(c); uiStackItem(p, c); }
}
// Sizes `child` along `stack`'s main axis as the stack's distribution says
// (stackSetDistribution): equal shares for FillEqually, shares by content for
// FillProportionally. Under Fill, the default, a row gives its free width to a
// child stack that has no hugging priority of its own, since a native stack view
// hugs its content at low priority; widgetSetHugging decides for everything else.
function uiStackItem(stack, child) {
  if (!stack._perryStack) return;
  const row = stack.style.flexDirection === "row";
  const distribution = stack._perryDistribution;
  if (distribution === 1 || distribution === 2) {
    child.style.flex = distribution === 1 ? "1 1 0%" : "1 1 auto";
  } else if (row && child._perryStack && child._perryHugging === undefined) {
    // Weight 1 on top of its content: a sibling with a low hugging priority of its
    // own (weight 250 - priority) takes nearly all the free width, as it would natively.
    child.style.flex = "1 1 auto";
  } else return;
  if (row) child.style.minWidth = "0"; else child.style.minHeight = "0";
}
// The widgets added to `el`: a Section's legend or a Disclosure's summary is its title.
function uiChildren(el) { return Array.from(el.children).filter(c => c !== el._perryTitle); }
function perry_ui_widget_remove_all_children(h) {
  const el = uiGet(h); if (!el) return;
  if (el._perryTitle) uiChildren(el).forEach(c => el.removeChild(c));
  else el.innerHTML = "";
}
function perry_ui_widget_remove_child(parentH, childH) {
  const p = uiGet(parentH), c = uiGet(childH);
  if (p && c && p.contains(c)) p.removeChild(c);
}
function perry_ui_widget_reorder_child(parentH, fromIdx, toIdx) {
  const p = uiGet(parentH); if (!p) return;
  const children = uiChildren(p);
  if (fromIdx >= 0 && fromIdx < children.length) {
    const [child] = children.splice(fromIdx, 1); p.removeChild(child);
    if (toIdx >= children.length) p.appendChild(child);
    else p.insertBefore(child, children[toIdx]);
  }
}
function perry_ui_widget_add_overlay(parentH, overlayH) {
  const p = uiGet(parentH), o = uiGet(overlayH);
  if (p && o) { o.style.position = "absolute"; p.appendChild(o); }
}
function perry_ui_widget_set_overlay_frame(overlayH, x, y, width, height) {
  const o = uiGet(overlayH); if (!o) return;
  o.style.left = x + "px"; o.style.top = y + "px"; o.style.width = width + "px"; o.style.height = height + "px";
}

// ---------- Styling ----------
function perry_ui_set_background(h, r, g, b, a) {
  const el = uiGet(h); if (el) el.style.backgroundColor = `rgba(${r*255|0},${g*255|0},${b*255|0},${a})`;
}
function perry_ui_set_foreground(h, r, g, b, a) {
  const el = uiGet(h); if (el) el.style.color = `rgba(${r*255|0},${g*255|0},${b*255|0},${a})`;
}
function perry_ui_set_font_size(h, size) { const el = uiGet(h); if (el) el.style.fontSize = size + "px"; }
function perry_ui_set_font_weight(h, weight) { const el = uiGet(h); if (el) el.style.fontWeight = weight; }
// `textSetFontWeight(widget, size, weight)` sets the size and the weight together.
// The weight is Apple's `systemFont(ofSize:weight:)` scale, which macOS uses as is:
// regular 0, medium 0.23, semibold 0.3, bold 0.4, heavy 0.56, black 0.62, and the
// light weights below 0. It is not linear, so CSS weights come from its named points.
const __appleFontWeights = [[-0.8, 100], [-0.6, 200], [-0.4, 300], [0, 400], [0.23, 500], [0.3, 600], [0.4, 700], [0.56, 800], [0.62, 900]];
function uiCssFontWeight(weight) {
  const w = Number(weight) || 0;
  const points = __appleFontWeights;
  if (w <= points[0][0]) return points[0][1];
  for (let i = 1; i < points.length; i++) {
    const [x1, y1] = points[i];
    if (w <= x1) {
      const [x0, y0] = points[i - 1];
      return __Math.round((y0 + (y1 - y0) * (w - x0) / (x1 - x0)) / 100) * 100;
    }
  }
  return 900;
}
function perry_ui_text_set_font_weight(h, size, weight) {
  const el = uiGet(h); if (!el) return;
  el.style.fontSize = size + "px";
  el.style.fontWeight = String(uiCssFontWeight(weight));
}
function perry_ui_set_font_family(h, family) { const el = uiGet(h); if (el) el.style.fontFamily = family; }
function perry_ui_set_padding(h, top, left, bottom, right) {
  const el = uiGet(h); if (!el) return;
  if (left === undefined) left = bottom = right = top;
  el.style.padding = `${top}px ${right}px ${bottom}px ${left}px`;
}
function perry_ui_set_frame(h, width, height) {
  const el = uiGet(h); if (!el) return;
  if (width > 0) el.style.width = width + "px";
  if (height > 0) el.style.height = height + "px";
}
function perry_ui_set_corner_radius(h, radius) { const el = uiGet(h); if (el) el.style.borderRadius = radius + "px"; }
function perry_ui_set_border(h, width, r, g, b, a) {
  const el = uiGet(h); if (el) el.style.border = `${width}px solid rgba(${r*255|0},${g*255|0},${b*255|0},${a})`;
}
// Joint border state for the Apple-style split setters
// (`widgetSetBorderColor` / `widgetSetBorderWidth`). CSS won't render a
// border unless style + color + width are all set in the same rule, so
// we cache (color, width) per handle and re-apply `el.style.border` on
// every change. Defaults match CALayer-ish behavior: missing color =
// black, missing width = 1px. Issue #185 Phase B closure.
const __perryBorderState = new Map();
function __perry_apply_border(h) {
  const el = uiGet(h);
  if (!el) return;
  const s = __perryBorderState.get(h) || {};
  const color = s.color || [0, 0, 0, 1];
  const width = s.width != null ? s.width : 1;
  const [r, g, b, a] = color;
  el.style.border = `${width}px solid rgba(${r*255|0},${g*255|0},${b*255|0},${a})`;
}
function perry_ui_widget_set_border_color(h, r, g, b, a) {
  const s = __perryBorderState.get(h) || {};
  s.color = [r, g, b, a];
  __perryBorderState.set(h, s);
  __perry_apply_border(h);
}
function perry_ui_widget_set_border_width(h, width) {
  const s = __perryBorderState.get(h) || {};
  s.width = width;
  __perryBorderState.set(h, s);
  __perry_apply_border(h);
}
// Text decoration (issue #185 Phase B closure). 0=none, 1=underline,
// 2=strikethrough. CSS `text-decoration` values map cleanly.
function perry_ui_text_set_decoration(h, decoration) {
  const el = uiGet(h);
  if (!el) return;
  const css = decoration === 1 ? "underline"
    : decoration === 2 ? "line-through"
    : "none";
  el.style.textDecoration = css;
}
// Issue #3621 — horizontal text alignment. Canonical Perry/AppKit values:
// 0=left, 1=right, 2=center, 3=justified, 4=natural. Maps to CSS
// `text-align` (natural → `start`, which follows the element's direction).
// Lines beyond `lines` are cut with an ellipsis; 0 removes the limit.
function perry_ui_text_set_number_of_lines(h, lines) {
  const el = uiGet(h); if (!el) return;
  const n = Number(lines);
  if (n > 0) {
    el.style.display = "-webkit-box";
    el.style.webkitBoxOrient = "vertical";
    el.style.webkitLineClamp = String(n);
    el.style.overflow = "hidden";
  } else {
    el.style.webkitLineClamp = "";
    el.style.overflow = "";
  }
}
function perry_ui_text_set_text_alignment(h, alignment) {
  const el = uiGet(h);
  if (!el) return;
  const css = alignment === 1 ? "right"
    : alignment === 2 ? "center"
    : alignment === 3 ? "justify"
    : alignment === 4 ? "start"
    : "left";
  el.style.textAlign = css;
}
// Issue #185 Phase B closure 11 — TextField borderless. Drops the
// rendered border so the input visually matches a non-bordered
// borderless setter on the Apple side.
function perry_ui_textfield_set_borderless(h, borderless) {
  const el = uiGet(h);
  if (!el) return;
  el.style.border = borderless ? "none" : "";
  // Also strip the default browser focus outline so "borderless"
  // really feels borderless. User can override with explicit
  // border / outline rules afterwards.
  el.style.outline = borderless ? "none" : "";
}
// Issue #185 Phase B closure 11 — Stack alignment via CSS flex.
// Numeric enum: 0=fill, 1=center, 2=leading, 3=trailing, 4=baseline.
// Maps to CSS `align-items` (cross-axis on flex containers).
// `alignment` is an NSLayoutAttribute, as on macOS where it goes to NSStackView
// unchanged (docs/src/ui/layout.md): it places children on the cross axis.
function perry_ui_stack_set_alignment(h, alignment) {
  const el = uiGet(h);
  if (!el) return;
  const value = {
    1: "flex-start", 3: "flex-start", 5: "flex-start",   // left, top, leading
    2: "flex-end", 4: "flex-end", 6: "flex-end",         // right, bottom, trailing
    7: "stretch", 8: "stretch",                          // width, height
    9: "center", 10: "center",                           // centerX, centerY
    11: "last baseline", 12: "first baseline",
  }[Number(alignment)];
  if (value) el.style.alignItems = value;
}
// Drop shadow (issue #185 Phase B closure 2). Same arg shape as the
// Apple CALayer twin — `(r,g,b,a)` is shadow color, `blur` is shadow
// radius, `(offsetX, offsetY)` is shadow offset (positive y = downward,
// matching CALayer + native HTML semantics).
function perry_ui_widget_set_shadow(h, r, g, b, a, blur, offsetX, offsetY) {
  const el = uiGet(h);
  if (!el) return;
  el.style.boxShadow = `${offsetX}px ${offsetY}px ${blur}px rgba(${r*255|0},${g*255|0},${b*255|0},${a})`;
}
function perry_ui_set_opacity(h, opacity) { const el = uiGet(h); if (el) el.style.opacity = opacity; }
function perry_ui_set_enabled(h, enabled) {
  // On a Toggle the checkbox is the control: disabling its wrapper leaves the keyboard working.
  const el = uiGet(h); if (el) { (el._inp || el).disabled = !enabled; el.style.pointerEvents = enabled ? "" : "none"; el.style.opacity = enabled ? "" : "0.5"; }
}
function perry_ui_set_tooltip(h, text) { const el = uiGet(h); if (el) el.title = text || ""; }
// On a Toggle the name goes on the checkbox: a screen reader ignores one on its wrapper.
function perry_ui_widget_set_accessibility_label(h, text) {
  const el = uiGet(h); if (el) (el._inp || el).setAttribute("aria-label", String(text));
}
// A `<label for>` bound to the field, or to the first form control inside a composite
// widget; the control gets an id the page does not use when it has none.
let labelSeq = 0;
function perry_ui_label_create(text, field) {
  const label = document.createElement("label");
  label.textContent = text === undefined ? "" : String(text);
  const f = uiGet(field);
  if (f) {
    const target = (f.matches && f.matches("input,textarea,select")) ? f
      : ((f.querySelector && f.querySelector("input,textarea,select")) || f);
    if (!target.id) {
      let id;
      do { id = "perry-field-" + (++labelSeq); } while (document.getElementById(id));
      target.id = id;
    }
    label.htmlFor = target.id;
  }
  return uiAlloc(label);
}
function perry_ui_set_control_size(h, size) { /* 0=regular 1=small 2=mini 3=large */
  const el = uiGet(h); if (!el) return;
  const sizes = ["", "0.85em", "0.75em", "1.2em"];
  el.style.fontSize = sizes[size] || "";
}
function perry_ui_set_widget_hidden(h, hidden) { const el = uiGet(h); if (el) el.style.display = hidden ? "none" : ""; }
function perry_ui_widget_set_background_gradient(h, r1, g1, b1, a1, r2, g2, b2, a2, direction) {
  const el = uiGet(h); if (!el) return;
  const c1 = `rgba(${r1*255|0},${g1*255|0},${b1*255|0},${a1})`, c2 = `rgba(${r2*255|0},${g2*255|0},${b2*255|0},${a2})`;
  const dir = direction === 1 ? "to right" : "to bottom";
  el.style.background = `linear-gradient(${dir}, ${c1}, ${c2})`;
}
function perry_ui_widget_set_max_width(h, maxWidth) {
    if (!Number.isFinite(maxWidth) || maxWidth < 0) return;
    const el = uiGet(h);
    if (!el) return;
    el.style.boxSizing = "border-box";
    el.style.width = "100%";
    el.style.minWidth = "0";
    el.style.maxWidth = maxWidth + "px";
    el.style.flexShrink = "1";
    el.style.marginLeft = "auto";
    el.style.marginRight = "auto";
}

function perry_ui_widget_set_width(h, w) {
    const el = uiGet(h);
    if (el) { el.style.width = w + "px"; el.style.minWidth = w + "px"; el.style.maxWidth = w + "px"; el.style.flexShrink = "0"; }
}
function perry_ui_widget_set_height(h, height) { const el = uiGet(h); if (el) el.style.height = height + "px"; }
// Below 250 a widget stretches to take its stack's free space, as a low hugging
// priority lets Auto Layout stretch it; from 250 up it keeps its natural size. The
// lower the priority, the larger its share, so the lowest one takes nearly all of it.
function perry_ui_widget_set_hugging(h, priority) {
  const el = uiGet(h); if (!el) return;
  el._perryHugging = Number(priority);
  if (el._perryHugging < 250) { el.style.flex = `${250 - __Math.max(0, el._perryHugging)} 1 0%`; el.style.minWidth = "0"; }
  else el.style.flex = "0 0 auto";
}
function perry_ui_widget_match_parent_width(h) { const el = uiGet(h); if (el) el.style.width = "100%"; }
function perry_ui_widget_match_parent_height(h) { const el = uiGet(h); if (el) el.style.height = "100%"; }
function perry_ui_widget_set_edge_insets(h, top, left, bottom, right) {
  perry_ui_set_padding(h, top, left, bottom, right);
}
function perry_ui_stack_set_detaches_hidden(h) { /* no-op in web */ }
// NSStackView distributions: 0 Fill, 1 FillEqually, 2 FillProportionally,
// 3 EqualSpacing, 4 EqualCentering.
function perry_ui_stack_set_distribution(h, distribution) {
  const el = uiGet(h); if (!el) return;
  el._perryDistribution = Number(distribution);
  el.style.justifyContent = el._perryDistribution === 3 ? "space-between"
    : el._perryDistribution === 4 ? "space-around" : "";
  for (const child of uiChildren(el)) uiStackItem(el, child);
}
function perry_ui_widget_set_context_menu(widgetH, menuH) { /* simplified stub */ }

// ---------- Animations ----------
// Canonical API: animateOpacity(target, durationSecs), animatePosition(dx, dy, durationSecs).
function perry_ui_animate_opacity(h, target, durationSecs) {
  const el = uiGet(h); if (!el) return;
  const cur = el.style.opacity === "" ? "1" : el.style.opacity;
  el.style.opacity = cur;
  el.style.transition = `opacity ${durationSecs}s ease`;
  requestAnimationFrame(() => { el.style.opacity = target; });
}
function perry_ui_animate_position(h, dx, dy, durationSecs) {
  const el = uiGet(h); if (!el) return;
  const m = /translate\(([-\d.]+)px,\s*([-\d.]+)px\)/.exec(el.style.transform || "");
  const curX = m ? parseFloat(m[1]) : 0;
  const curY = m ? parseFloat(m[2]) : 0;
  el.style.transform = `translate(${curX}px, ${curY}px)`;
  el.style.transition = `transform ${durationSecs}s ease`;
  requestAnimationFrame(() => { el.style.transform = `translate(${curX + dx}px, ${curY + dy}px)`; });
}

// ---------- Events ----------
// Issue #1865: display-link callbacks. One-shot per registration, like
// requestAnimationFrame. The id we return matches the rAF id so cancelFrame
// can hand it straight to cancelAnimationFrame. timestampMs is rAF's
// DOMHighResTimeStamp; deltaMs is computed per stable WASM function-table
// index because the JS closure wrapper crossing the WASM boundary is freshly
// allocated on each call. This keeps the idiomatic
// `function loop(t,dt){ ...; onFrame(loop); }` pattern accurate.
const __perryFrameLastByFuncIdx = new Map();
function perry_ui_on_frame(callback) {
  if (!callback || typeof callback.funcIdx === 'undefined') return 0;
  const key = callback.funcIdx | 0;
  const id = requestAnimationFrame((ts) => {
    const prev = __perryFrameLastByFuncIdx.get(key);
    const dt = (typeof prev === 'number' && ts >= prev) ? ts - prev : 0;
    __perryFrameLastByFuncIdx.set(key, ts);
    callWasmClosure(callback, ts, dt);
  });
  return id;
}
function perry_ui_cancel_frame(id) { cancelAnimationFrame(id); }

// On a Toggle, a click on the wrapper also clicks its checkbox and both reach the wrapper.
function perry_ui_set_on_click(h, callback) {
  const el = uiGet(h); if (el) (el._inp || el).addEventListener("click", () => callWasmClosure(callback));
}
function perry_ui_set_on_hover(h, callback) {
  const el = uiGet(h); if (!el) return;
  el.addEventListener("mouseenter", () => callWasmClosure(callback, true));
  el.addEventListener("mouseleave", () => callWasmClosure(callback, false));
}
function perry_ui_set_on_double_click(h, callback) {
  const el = uiGet(h); if (el) el.addEventListener("dblclick", () => callWasmClosure(callback));
}
// widgetSetOnClick makes any widget a button: it takes the pointer cursor, keyboard
// focus, and Enter or Space to activate it, as a native button would.
function perry_ui_widget_set_on_click(h, callback) {
  const el = uiGet(h); if (!el) return;
  // A Toggle's checkbox is already a focusable control.
  if (el._inp) return perry_ui_set_on_click(h, callback);
  el.addEventListener("click", () => callWasmClosure(callback));
  if (el.tagName === "BUTTON") return;
  el.style.cursor = "pointer";
  if (!el.hasAttribute("tabindex")) el.tabIndex = 0;
  if (!el.hasAttribute("role")) el.setAttribute("role", "button");
  el.addEventListener("keydown", (event) => {
    if (event.target !== el || (event.key !== "Enter" && event.key !== " ")) return;
    event.preventDefault();
    callWasmClosure(callback);
  });
}

// ---------- State ----------
function perry_ui_state_create(initial) { return uiStateCreate(initial); }
function perry_ui_state_get(h) { return uiStateGet(h); }
function perry_ui_state_set(h, v) { uiStateSet(h, v); }
function perry_ui_state_on_change(stateH, callback) {
  const s = uiStates.get(stateH);
  if (s) s.subscribers.push((val) => callWasmClosure(callback, val));
}
function perry_ui_state_bind_text(stateH, widgetH) {
  const el = uiGet(widgetH), s = uiStates.get(stateH);
  if (el && s) { el.textContent = String(s._value ?? ""); s.subscribers.push(v => { el.textContent = String(v ?? ""); }); }
}
function perry_ui_state_bind_text_numeric(stateH, widgetH) { perry_ui_state_bind_text(stateH, widgetH); }
function perry_ui_state_bind_slider(stateH, widgetH) {
  const el = uiGet(widgetH), s = uiStates.get(stateH);
  if (el && s) {
    el.value = s._value; s.subscribers.push(v => { el.value = v; });
    el.addEventListener("input", () => uiStateSet(stateH, parseFloat(el.value)));
  }
}
function perry_ui_state_bind_toggle(stateH, widgetH) {
  const wrap = uiGet(widgetH), s = uiStates.get(stateH);
  if (wrap && s) {
    const inp = wrap._inp || wrap.querySelector("input");
    if (inp) { inp.checked = !!s._value; s.subscribers.push(v => { inp.checked = !!v; }); }
  }
}
// Issue #5076: programmatically set a Toggle's on/off state (0 = off, non-zero = on).
function perry_ui_toggle_set_state(widgetH, on) {
  const wrap = uiGet(widgetH);
  if (!wrap) return;
  const inp = wrap._inp || wrap.querySelector("input");
  if (inp) inp.checked = !!on;
}
function perry_ui_state_bind_visibility(stateH, widgetH) {
  const el = uiGet(widgetH), s = uiStates.get(stateH);
  if (el && s) {
    el.style.display = s._value ? "" : "none";
    s.subscribers.push(v => { el.style.display = v ? "" : "none"; });
  }
}
function perry_ui_state_bind_foreach(stateH, parentH, templateClosure) {
  const s = uiStates.get(stateH);
  if (!s) return;
  function rebuild(val) {
    const p = uiGet(parentH); if (!p) return;
    p.innerHTML = "";
    const count = typeof val === 'number' ? val : (Array.isArray(val) ? val.length : 0);
    for (let i = 0; i < count; i++) {
      const childVal = callWasmClosure(templateClosure, i);
      const childEl = uiGet(typeof childVal === 'number' ? childVal : 0);
      if (childEl) p.appendChild(childEl);
    }
  }
  rebuild(s._value);
  s.subscribers.push(rebuild);
}
function perry_ui_state_bind_textfield(stateH, widgetH) {
  const el = uiGet(widgetH), s = uiStates.get(stateH);
  if (el && s) {
    el.value = String(s._value ?? "");
    s.subscribers.push(v => { el.value = String(v ?? ""); });
    el.addEventListener("input", () => uiStateSet(stateH, el.value));
  }
}

// ---------- Issue #1392: keyed state + setText registry ----------
// The state_desugar pass (crates/perry-transform/src/state_desugar.rs) lowers
// `state<T>` to a synthetic, string-keyed registry API rather than the
// handle-based `perry_ui_state_create` surface above:
//   let c = state(0)      -> __state_init("__state_0", 0)
//   c.value / c.get()     -> __state_get("__state_0")
//   c.set(v)              -> __state_set("__state_0", v)
//   c.text()              -> Text("0", "__state_0")   (registers via uiTextRegister)
// The synth id ("__state_0") is reused as both the state key and the Text
// widget's setText id, so a write fans out to every bound widget. This
// mirrors the native runtime (perry-runtime/src/ui_text_registry.rs:
// js_state_init / js_state_get / js_state_set + perry_arkts_set_text).
const keyedStates = new Map();    // synth id -> current value
const uiTextIds = new Map();      // text id  -> [widget handle, ...]
const keyedNavstack = new Map();  // synth id -> [{ name, handle }, ...]
const keyedForeach = new Map();   // synth id -> [{ host, render }, ...]

function uiTextRegister(handle, id) {
  let list = uiTextIds.get(id);
  if (!list) { list = []; uiTextIds.set(id, list); }
  list.push(handle);
}

function perry_ui_set_text(id, value) {
  const list = uiTextIds.get(id);
  if (!list) return;
  const str = (value === undefined || value === null) ? "" : String(value);
  for (const h of list) { const el = uiGet(h); if (el) el.textContent = str; }
}

function perry_ui_state_init(id, initial) { keyedStates.set(id, initial); }
function perry_ui_state_get_keyed(id) {
  return keyedStates.has(id) ? keyedStates.get(id) : undefined;
}
function perry_ui_state_set_keyed(id, value) {
  keyedStates.set(id, value);
  perry_ui_set_text(id, value);          // reactive Text re-render
  navstackDispatchKeyed(id, value);      // route visibility
  foreachDispatchKeyed(id, value);       // dynamic-list re-render
}

function foreachRenderKeyed(host, render, value) {
  const p = uiGet(host); if (!p) return;
  p.innerHTML = "";
  const count = typeof value === 'number' ? value : (Array.isArray(value) ? value.length : 0);
  for (let i = 0; i < count; i++) {
    const childVal = callWasmClosure(render, i);
    const childEl = uiGet(typeof childVal === 'number' ? childVal : 0);
    if (childEl) p.appendChild(childEl);
  }
}
function foreachDispatchKeyed(id, value) {
  const binds = keyedForeach.get(id); if (!binds) return;
  for (const b of binds) foreachRenderKeyed(b.host, b.render, value);
}
function perry_ui_foreach_register(id, host, render) {
  let list = keyedForeach.get(id);
  if (!list) { list = []; keyedForeach.set(id, list); }
  list.push({ host, render });
  if (keyedStates.has(id)) foreachRenderKeyed(host, render, keyedStates.get(id));
}

function navstackDispatchKeyed(id, value) {
  const routes = keyedNavstack.get(id); if (!routes) return;
  const cur = (value === undefined || value === null) ? "" : String(value);
  for (const r of routes) { const el = uiGet(r.handle); if (el) el.style.display = (r.name === cur) ? "" : "none"; }
}
function perry_ui_navstack_register_route(id, name, body) {
  let list = keyedNavstack.get(id);
  if (!list) { list = []; keyedNavstack.set(id, list); }
  list.push({ name, handle: body });
  if (keyedStates.has(id)) {
    const cur = String(keyedStates.get(id));
    const el = uiGet(body); if (el && name !== cur) el.style.display = "none";
  }
}

// ---------- Text/Button/TextField ops ----------
function perry_ui_text_set_string(h, text) { const el = uiGet(h); if (el) el.textContent = String(text ?? ""); }
function perry_ui_text_set_selectable(h, selectable) { const el = uiGet(h); if (el) el.style.userSelect = selectable ? "text" : "none"; }
function perry_ui_text_set_wraps(h) { const el = uiGet(h); if (el) el.style.wordWrap = "break-word"; }
function perry_ui_text_set_color(h, r, g, b, a) { perry_ui_set_foreground(h, r, g, b, a); }
function perry_ui_text_set_letter_spacing(h, points) { const el = uiGet(h); if (el) el.style.letterSpacing = points === 0 ? "normal" : points + "px"; }
function perry_ui_text_set_line_height(h, multiple) { const el = uiGet(h); if (el && multiple > 0) el.style.lineHeight = multiple === 1 ? "normal" : String(multiple); }
function perry_ui_button_set_bordered(h, bordered) { const el = uiGet(h); if (el) el.style.border = bordered ? "" : "none"; }
function perry_ui_button_set_title(h, title) { const el = uiGet(h); if (el) el.textContent = title; }
function perry_ui_button_set_text_color(h, r, g, b, a) { perry_ui_set_foreground(h, r, g, b, a); }
function perry_ui_button_set_image(h, name, pointSize) { /* SF symbols not available in web */ }
function perry_ui_button_set_content_tint_color(h, r, g, b, a) { perry_ui_set_foreground(h, r, g, b, a); }
function perry_ui_button_set_image_position() { /* no-op in web */ }
function perry_ui_textfield_focus(h) { const el = uiGet(h); if (el) el.focus(); }
function perry_ui_textfield_set_string(h, text) { const el = uiGet(h); if (el) el.value = String(text ?? ""); }
function perry_ui_textfield_get_string(h) { const el = uiGet(h); return el ? el.value : ""; }
// Any other type falls back to "text", so a TextField never becomes another control.
const TEXTFIELD_INPUT_TYPES = new Set(["text", "tel", "email", "number", "url", "search"]);
function perry_ui_textfield_set_input_type(h, type) {
  const el = uiGet(h);
  if (el && el.tagName === "INPUT" && el.type !== "password") el.type = TEXTFIELD_INPUT_TYPES.has(String(type)) ? String(type) : "text";
}
function perry_ui_textfield_blur_all() { if (document.activeElement) document.activeElement.blur(); }
function perry_ui_textfield_set_on_submit(h, callback) {
  const el = uiGet(h); if (el) el.addEventListener("keydown", (e) => { if (e.key === "Enter") callWasmClosure(callback); });
}
function perry_ui_textfield_set_on_focus(h, callback) {
  const el = uiGet(h); if (el) el.addEventListener("focus", () => callWasmClosure(callback));
}

// ---------- ScrollView ----------
function perry_ui_scrollview_set_child(scrollH, childH) {
  const s = uiGet(scrollH), c = uiGet(childH);
  if (s && c) { s.innerHTML = ""; s.appendChild(c); }
}
function perry_ui_scrollview_scroll_to(scrollH, childH) {
  const c = uiGet(childH); if (c) c.scrollIntoView({ behavior: "smooth" });
}
function perry_ui_scrollview_get_offset(scrollH) { const s = uiGet(scrollH); return s ? s.scrollTop : 0; }
function perry_ui_scrollview_set_offset(scrollH, offset) { const s = uiGet(scrollH); if (s) s.scrollTop = offset; }

// ---------- Layout ----------
function perry_ui_vstack_create_with_insets(spacing, top, left, bottom, right) {
  const h = perry_ui_vstack_create(spacing);
  const el = uiGet(h); if (el) el.style.padding = `${top}px ${right}px ${bottom}px ${left}px`;
  return h;
}
function perry_ui_hstack_create_with_insets(spacing, top, left, bottom, right) {
  const h = perry_ui_hstack_create(spacing);
  const el = uiGet(h); if (el) el.style.padding = `${top}px ${right}px ${bottom}px ${left}px`;
  return h;
}

// ---------- Navigation ----------
function perry_ui_navstack_push(h, bodyH) {
  const nav = uiGet(h), body = uiGet(bodyH);
  if (nav && body) { nav._navStack = nav._navStack || []; nav._navStack.push(Array.from(nav.children)); nav.innerHTML = ""; nav.appendChild(body); }
}
function perry_ui_navstack_pop(h) {
  const nav = uiGet(h); if (!nav || !nav._navStack?.length) return;
  const prev = nav._navStack.pop(); nav.innerHTML = ""; prev.forEach(c => nav.appendChild(c));
}
// Links and the router. A route is `location.pathname + search + hash`. routerNavigate
// pushes it onto the session history; it, a Link click and back/forward (popstate) all
// notify every routerOnChange listener. A plain click on a same-origin Link navigates
// client-side; every other click keeps the browser default.
const routeListeners = [];
function perry_ui_router_current_path() {
  return location.pathname + location.search + location.hash;
}
function notifyRouteListeners() {
  // Read per call: a listener that navigates moves the route under the rest. A copy: a
  // listener registered meanwhile waits for the next change.
  for (const cb of [...routeListeners]) callWasmClosure(cb, perry_ui_router_current_path());
}
if (typeof window !== "undefined" && typeof window.addEventListener === "function") {
  window.addEventListener("popstate", notifyRouteListeners);
}
function pushRoute(url) {
  if (url.href !== location.href) history.pushState(null, "", url.href);
}
function perry_ui_router_navigate(path) {
  pushRoute(new URL(String(path), location.href));
  notifyRouteListeners();
}
function perry_ui_router_on_change(callback) {
  if (callback !== undefined) routeListeners.push(callback);
}
function perry_ui_link_create(text, href) {
  const a = document.createElement("a");
  a.textContent = text === undefined ? "" : String(text);
  // A `javascript:` href would run script on a click; native ignores it too.
  let scheme;
  try { scheme = new URL(String(href), location.href).protocol; } catch (_) {}
  if (scheme === "javascript:") return uiAlloc(a);
  a.setAttribute("href", href === undefined ? "" : String(href));
  a.addEventListener("click", (e) => {
    if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    if ((a.target && a.target !== "_self") || a.hasAttribute("download")) return;
    let url;
    try { url = new URL(a.href, location.href); } catch (_) { return; }
    // Opaque origins (file:, mailto:, data:) all read "null", so they compare equal.
    if (!/^https?:$/.test(url.protocol) || url.origin !== location.origin) return;
    // The browser scrolls to a fragment of this page and fires popstate itself.
    if (url.href.includes("#") && url.pathname === location.pathname && url.search === location.search) return;
    try { pushRoute(url); } catch (_) { return; }
    e.preventDefault();
    notifyRouteListeners();
  });
  return uiAlloc(a);
}

// ---------- Picker ----------
function perry_ui_picker_add_item(h, title) {
  const el = uiGet(h); if (!el) return;
  const opt = document.createElement("option"); opt.textContent = title; el.appendChild(opt);
}
function perry_ui_picker_set_selected(h, index) { const el = uiGet(h); if (el) el.selectedIndex = index; }
function perry_ui_picker_get_selected(h) { const el = uiGet(h); return el ? el.selectedIndex : -1; }
function perry_ui_wheel_picker_add_item(h, title) {
  const el = uiGet(h); if (!el) return;
  const opt = document.createElement("option");
  opt.textContent = title; opt.style.scrollSnapAlign = "center"; el.appendChild(opt);
}
function perry_ui_wheel_picker_set_selected(h, index) { const el = uiGet(h); if (el) el.selectedIndex = index; }
function perry_ui_wheel_picker_get_selected(h) { const el = uiGet(h); return el ? el.selectedIndex : -1; }
// RadioGroup: one `<fieldset>` whose radios share a name, each inside its own `<label>`;
// onChange receives the chosen index, as Picker's does. An index is a radio's place among
// the labels the group holds now, so clearing the group leaves no stale radio.
let radioGroupSeq = 0;
const radioGroupRadios = (fs) => [...fs.children].map(label => label._radio).filter(Boolean);
function perry_ui_radio_group_create(callback) {
  const fs = document.createElement("fieldset");
  fs.setAttribute("role", "radiogroup");
  fs.style.display = "flex"; fs.style.flexDirection = "column"; fs.style.gap = "4px";
  fs.style.border = "none"; fs.style.padding = "0"; fs.style.margin = "0"; fs.style.minWidth = "0";
  fs._perryCallback = callback;
  fs._radioName = "perry-radio-" + (++radioGroupSeq);
  return uiAlloc(fs);
}
function perry_ui_radio_group_add_item(h, title) {
  const fs = uiGet(h); if (!fs) return;
  const label = document.createElement("label");
  label.style.display = "flex"; label.style.alignItems = "center"; label.style.gap = "8px";
  const input = document.createElement("input"); input.type = "radio"; input.name = fs._radioName;
  input.addEventListener("change", () => {
    if (input.checked && fs._perryCallback !== undefined) callWasmClosure(fs._perryCallback, radioGroupRadios(fs).indexOf(input));
  });
  label.appendChild(input);
  label._radio = input;
  const text = document.createElement("span"); text.textContent = title; label.appendChild(text);
  fs.appendChild(label);
}
function perry_ui_radio_group_set_selected(h, index) {
  const fs = uiGet(h); if (fs) radioGroupRadios(fs).forEach((r, i) => { r.checked = i === (index | 0); });
}
function perry_ui_radio_group_get_selected(h) {
  const fs = uiGet(h); return fs ? radioGroupRadios(fs).findIndex(r => r.checked) : -1;
}

// ---------- Image ----------
// A symbol is `symbols/<name>.svg` beside the page, drawn as a mask over the current
// colour so imageSetTint colours it the way it colours a native symbol image. The
// browser has no system symbol set; the app ships the SVGs it names, and a missing
// file leaves the space empty.
function perry_ui_image_create_symbol(name) {
  const el = document.createElement("span");
  const url = `url("symbols/${encodeURIComponent(String(name ?? ""))}.svg")`;
  el.ariaHidden = "true";
  el.style.display = "inline-block";
  el.style.flexShrink = "0";
  el.style.width = "1em";
  el.style.height = "1em";
  el.style.backgroundColor = "currentColor";
  for (const prefix of ["webkitMask", "mask"]) {
    el.style[prefix + "Image"] = url;
    el.style[prefix + "Size"] = "contain";
    el.style[prefix + "Repeat"] = "no-repeat";
    el.style[prefix + "Position"] = "center";
  }
  return uiAlloc(el);
}
function perry_ui_image_create_url(url, alt) {
  const el = document.createElement("img");
  el.src = url || "";
  if (alt) el.alt = alt;
  el.style.objectFit = "cover";
  return uiAlloc(el);
}
function perry_ui_image_set_size(h, width, height) {
  const el = uiGet(h); if (!el) return;
  if (width) el.style.width = width + "px"; if (height) el.style.height = height + "px";
}
function perry_ui_image_set_tint(h, r, g, b, a) { perry_ui_set_foreground(h, r, g, b, a); }

// ---------- WebView (issue #658 Phase 5 web target) ----------
// Renders an <iframe>. Cross-origin restrictions limit what we can hook:
// `onShouldNavigate` only fires for same-origin nav (we observe via the
// `load` event and inspect contentWindow.location); `onLoaded` fires
// after the iframe's `load` event for any nav; `onError` is delivered
// when the iframe fails to load (same-origin only). Custom UA is
// browser-controlled and can't be overridden from JS.
//
// v2-C cross-origin postMessage bridge: when a `postMessage` arrives
// from the iframe's contentWindow, we route it to the per-handle
// onMessage closure if any. The user wires this from TS via
// `webviewEvaluateJs(handle, "window.parent.postMessage(payload, '*')")`
// from inside the embedded page (or the embedded page can call
// `window.parent.postMessage(...)` directly). This is the standard
// cross-origin message channel — both sides must opt in.
function perry_ui_webview_create(url, _width, _height, _ephemeral) {
  const el = document.createElement("iframe");
  el.src = url || "about:blank";
  el.setAttribute("sandbox", "allow-scripts allow-same-origin allow-forms allow-popups");
  el.style.border = "0";
  el.style.width = "100%";
  el.style.height = "100%";
  el._perry_state = { allowed: [], onShould: null, onLoaded: null, onError: null };
  // v2-C: cross-origin postMessage is a TS-side concern — user code
  // calls `window.addEventListener("message", e => ...)` directly to
  // receive frames from the iframe's contentWindow. To send TO the
  // iframe, use `webviewEvaluateJs(handle, "window.postMessage(...)")`.
  // See the JSDoc on the WebView() type declaration for the working
  // pattern. We don't expose a cross-platform onMessage / postMessage
  // FFI in v1 because that's the Tauri/Electron path Perry's WebView
  // explicitly avoids per the #658 design discussion.
  el.addEventListener("load", () => {
    const st = el._perry_state;
    let url = "";
    try { url = el.contentWindow?.location?.href || el.src; } catch { url = el.src; }
    if (st.onShould && st.allowed.length > 0) {
      // Best-effort allowlist — for cross-origin URIs, contentWindow throws.
      try {
        const host = new URL(url).hostname;
        const ok = st.allowed.some(d => host === d || host.endsWith("." + d));
        if (!ok) { el.src = "about:blank"; return; }
      } catch {}
    }
    if (st.onLoaded) st.onLoaded(url);
  });
  el.addEventListener("error", () => {
    const st = el._perry_state;
    if (st.onError) st.onError(0, "iframe load error");
  });
  return uiAlloc(el);
}
function perry_ui_webview_set_user_agent(_h, _ua) { /* not configurable from JS */ }
function perry_ui_webview_set_allowed_domains(h, arr) {
  const el = uiGet(h); if (!el || !el._perry_state) return;
  el._perry_state.allowed = Array.isArray(arr) ? arr.slice() : [];
}
function perry_ui_webview_set_ephemeral(_h, _e) { /* iframe storage = parent storage; isolation needs a fresh tab */ }
function perry_ui_webview_set_on_should_navigate(h, cb) { const el = uiGet(h); if (el?._perry_state) el._perry_state.onShould = cb; }
function perry_ui_webview_set_on_loaded(h, cb) { const el = uiGet(h); if (el?._perry_state) el._perry_state.onLoaded = cb; }
function perry_ui_webview_set_on_error(h, cb) { const el = uiGet(h); if (el?._perry_state) el._perry_state.onError = cb; }
function perry_ui_webview_load_url(h, url) { const el = uiGet(h); if (el) el.src = url; }
function perry_ui_webview_reload(h) {
  const el = uiGet(h); if (!el) return;
  try { el.contentWindow?.location?.reload(); } catch { el.src = el.src; }
}
function perry_ui_webview_go_back(h) { const el = uiGet(h); if (!el) return; try { el.contentWindow?.history?.back(); } catch {} }
function perry_ui_webview_go_forward(h) { const el = uiGet(h); if (!el) return; try { el.contentWindow?.history?.forward(); } catch {} }
function perry_ui_webview_can_go_back(h) {
  const el = uiGet(h); if (!el) return 0;
  try { return (el.contentWindow?.history?.length || 0) > 1 ? 1 : 0; } catch { return 0; }
}
function perry_ui_webview_evaluate_js(h, js, cb) {
  const el = uiGet(h); if (!el) { if (cb) cb(""); return; }
  // Same-origin only — cross-origin contentWindow access throws.
  try {
    const result = el.contentWindow?.eval(js);
    if (cb) cb(result == null ? "" : String(result));
  } catch {
    if (cb) cb("");
  }
}
function perry_ui_webview_clear_cookies(_h) { /* iframe shares storage with parent */ }

// ---------- ProgressView ----------
function perry_ui_progressview_set_value(h, value) { const el = uiGet(h); if (el) { el.max = 1; el.value = value; } }

// ---------- Canvas ----------
function perry_ui_canvas_fill_rect(h, x, y, w, ht) { const el = uiGet(h); if (el?._ctx) el._ctx.fillRect(x, y, w, ht); }
function perry_ui_canvas_stroke_rect(h, x, y, w, ht) { const el = uiGet(h); if (el?._ctx) el._ctx.strokeRect(x, y, w, ht); }
function perry_ui_canvas_clear_rect(h, x, y, w, ht) { const el = uiGet(h); if (el?._ctx) el._ctx.clearRect(x, y, w || el.width, ht || el.height); }
function perry_ui_canvas_set_fill_color(h, r, g, b, a) { const el = uiGet(h); if (el?._ctx) el._ctx.fillStyle = `rgba(${r*255|0},${g*255|0},${b*255|0},${a})`; }
function perry_ui_canvas_set_stroke_color(h, r, g, b, a) { const el = uiGet(h); if (el?._ctx) el._ctx.strokeStyle = `rgba(${r*255|0},${g*255|0},${b*255|0},${a})`; }
// _pathPts mirrors the moveTo/lineTo points for fillGradient; a 2D context does not expose its path.
function perry_ui_canvas_begin_path(h) { const el = uiGet(h); if (el?._ctx) { el._ctx.beginPath(); el._pathPts = []; } }
function perry_ui_canvas_move_to(h, x, y) { const el = uiGet(h); if (el?._ctx) { el._ctx.moveTo(x, y); (el._pathPts ||= []).push([x, y]); } }
function perry_ui_canvas_line_to(h, x, y) { const el = uiGet(h); if (el?._ctx) { el._ctx.lineTo(x, y); (el._pathPts ||= []).push([x, y]); } }
function perry_ui_canvas_arc(h, x, y, radius, startAngle, endAngle) { const el = uiGet(h); if (el?._ctx) el._ctx.arc(x, y, radius, startAngle, endAngle); }
function perry_ui_canvas_close_path(h) { const el = uiGet(h); if (el?._ctx) el._ctx.closePath(); }
function perry_ui_canvas_fill(h) { const el = uiGet(h); if (el?._ctx) el._ctx.fill(); }
function perry_ui_canvas_stroke(h) { const el = uiGet(h); if (el?._ctx) el._ctx.stroke(); }
function perry_ui_canvas_set_line_width(h, w) { const el = uiGet(h); if (el?._ctx) el._ctx.lineWidth = w; }
function perry_ui_canvas_fill_text(h, text, x, y) { const el = uiGet(h); if (el?._ctx) el._ctx.fillText(text, x, y); }
function perry_ui_canvas_set_font(h, font) { const el = uiGet(h); if (el?._ctx) el._ctx.font = font; }

function perry_ui_load_image(url) {
    const key = String(url || "");
    if (perryImageCache.has(key)) return perryImageCache.get(key).promise;
    const img = new Image();
    const asset = { url: key, element: img, width: 0, height: 0, ready: false, error: null };
    const promise = new Promise((resolve, reject) => {
        img.onload = () => {
            asset.width = img.naturalWidth || img.width || 0;
            asset.height = img.naturalHeight || img.height || 0;
            asset.ready = true;
            resolve(asset);
        };
        img.onerror = () => {
            asset.error = new Error(`Failed to load image: ${key}`);
            reject(asset.error);
        };
        img.src = key;
        if (img.decode) img.decode().then(() => {
            if (!asset.ready) {
                asset.width = img.naturalWidth || img.width || 0;
                asset.height = img.naturalHeight || img.height || 0;
                asset.ready = true;
                resolve(asset);
            }
        }).catch(() => { /* onerror covers network/decode failures */ });
    });
    asset.promise = promise;
    perryImageCache.set(key, asset);
    return promise;
}

function perry_ui_canvas_draw_image(h, image, ...args) {
    const el = (typeof getHandle === "function") ? getHandle(h) : uiGet(h);
    const ctx = el && el._ctx;
    const asset = image && image.element ? image : null;
    if (!ctx || !asset || !asset.ready || !asset.element) return;
    if (args.length === 2) {
        ctx.drawImage(asset.element, args[0], args[1]);
    } else if (args.length === 4) {
        ctx.drawImage(asset.element, args[0], args[1], args[2], args[3]);
    } else if (args.length >= 8) {
        const [sx, sy, sw, sh, dx, dy, dw, dh] = args;
        const srcW = sw > 0 ? sw : asset.width;
        const srcH = sh > 0 ? sh : asset.height;
        const dstW = dw > 0 ? dw : srcW;
        const dstH = dh > 0 ? dh : srcH;
        if (srcW <= 0 || srcH <= 0 || dstW <= 0 || dstH <= 0) return;
        ctx.drawImage(asset.element, sx, sy, srcW, srcH, dx, dy, dstW, dstH);
    }
}

function perry_ui_canvas_fill_gradient(h, r1, g1, b1, a1, r2, g2, b2, a2, direction) {
  const el = uiGet(h); const pts = el?._pathPts;
  if (!el?._ctx || !pts || pts.length < 2) return;
  const ctx = el._ctx;
  const grad = direction < 0.5 ? ctx.createLinearGradient(0, 0, 0, el.height) : ctx.createLinearGradient(0, 0, el.width, 0);
  grad.addColorStop(0, `rgba(${r1*255|0},${g1*255|0},${b1*255|0},${a1})`);
  grad.addColorStop(1, `rgba(${r2*255|0},${g2*255|0},${b2*255|0},${a2})`);
  // The area between the path and the bottom edge, as an area chart; Path2D and
  // save/restore leave the current path and fillStyle as they were.
  const area = new Path2D();
  pts.forEach(([x, y], i) => i ? area.lineTo(x, y) : area.moveTo(x, y));
  area.lineTo(pts[pts.length - 1][0], el.height); area.lineTo(pts[0][0], el.height); area.closePath();
  ctx.save(); ctx.fillStyle = grad; ctx.fill(area); ctx.restore();
}

// ---------- Menu ----------
function perry_ui_menu_create() { const m = document.createElement("div"); m._items = []; return uiAlloc(m); }
function perry_ui_menu_add_item(menuH, title, callback) {
  const m = uiGet(menuH); if (!m) return;
  m._items.push({ title, callback, shortcut: null });
}
function perry_ui_menu_add_item_with_shortcut(menuH, title, callback, shortcut) {
  const m = uiGet(menuH); if (!m) return;
  m._items.push({ title, callback, shortcut });
}
function perry_ui_menu_add_separator(menuH) { const m = uiGet(menuH); if (m) m._items.push({ separator: true }); }
function perry_ui_menu_add_submenu(menuH, title, submenuH) {
  const m = uiGet(menuH); if (m) m._items.push({ title, submenu: submenuH });
}
function perry_ui_menu_clear(menuH) { const m = uiGet(menuH); if (m) m._items.length = 0; }
function perry_ui_menu_add_standard_action(menuH, title, selector, shortcut) { perry_ui_menu_add_item_with_shortcut(menuH, title, undefined, shortcut); }
function perry_ui_menubar_create() { const bar = document.createElement("div"); bar.style.display = "flex"; bar.style.background = "#f0f0f0"; bar.style.padding = "2px 8px"; bar._menus = []; return uiAlloc(bar); }
function perry_ui_menubar_add_menu(barH, title, menuH) {
  const bar = uiGet(barH); if (!bar) return;
  bar._menus.push({ title, menuH });
  const btn = document.createElement("button");
  btn.textContent = title; btn.style.border = "none"; btn.style.background = "transparent"; btn.style.padding = "4px 8px"; btn.style.cursor = "pointer";
  bar.appendChild(btn);
}
function perry_ui_menubar_attach(barH) {
  const bar = uiGet(barH); if (!bar) return;
  const root = uiGetRoot(); root.insertBefore(bar, root.firstChild);
}

// ---------- Clipboard ----------
function perry_ui_clipboard_read() { /* async in browser, return empty for now */ return ""; }
function perry_ui_clipboard_write(text) { try { navigator.clipboard.writeText(text); } catch(e) {} }

// ---------- Dialog ----------
function perry_ui_open_file_dialog(callback) {
  const input = document.createElement("input"); input.type = "file";
  input.addEventListener("change", () => { if (input.files.length) callWasmClosure(callback, input.files[0].name); });
  input.click();
}
function perry_ui_open_folder_dialog(callback) { perry_ui_open_file_dialog(callback); }
// The picked file's name and its contents as a base64 `data:` URL; ("", "") on cancel and
// (name, "") for a file that cannot be read. The input stays in the document while the
// dialog is open: some browsers ignore click() on a detached file input. A browser that
// refuses to open the dialog sends no event, so the next call removes that input.
let fileDataInput;
function perry_ui_open_file_dialog_data(accept, callback) {
  if (fileDataInput) fileDataInput.remove();
  const input = fileDataInput = document.createElement("input"); input.type = "file";
  if (accept) input.accept = String(accept);
  input.style.display = "none";
  const picked = () => {
    const file = input.files && input.files[0];
    input.remove();
    if (!file) { callWasmClosure(callback, "", ""); return; }
    const reader = new FileReader();
    reader.onload = () => callWasmClosure(callback, file.name, String(reader.result));
    reader.onerror = () => callWasmClosure(callback, file.name, "");
    reader.readAsDataURL(file);
  };
  input.addEventListener("change", picked);
  input.addEventListener("cancel", picked);
  document.body.appendChild(input);
  input.click();
}
function perry_ui_save_file_dialog(callback, defaultName) {
  const name = prompt("Save as:", defaultName || "file.txt");
  if (name) callWasmClosure(callback, name);
}
function perry_ui_alert(title, message, buttons, callback) {
  alert((title || "") + "\n" + (message || ""));
  if (callback !== undefined) callWasmClosure(callback, 0);
}

// ---------- Keyboard ----------

// Continuous keyboard events (issue #1864). Mirrors the macOS contract:
// one document-level listener routes events to whichever widget owns
// `__perryFocusedWidget`, with a `0`-keyed fallback for app-level handlers.
//
// `KeyboardEvent.code` is normalised to the same canonical names declared in
// `perry-ui::keys` (lowercase letters, "ArrowLeft", "Space", …). Names not in
// the canonical set are ignored — same behaviour as the native LUT.
const __perryKeyDownCBs = new Map();
const __perryKeyUpCBs = new Map();
let __perryFocusedWidget = 0;
let __perryAppKeyDownCB; // f64 callback
let __perryAppKeyUpCB;
const __perryHeldKeys = new Set();
let __perryCurrentMods = 0;
let __perryKbdInstalled = false;

// `KeyboardEvent.code` → numeric `Key` enum value (matches perry-ui::keys).
// Returns 0 (`Key.Unknown`) for codes outside the canonical set.
function __perryCodeToKey(code) {
  if (code.length === 4 && code.startsWith("Key")) {
    const c = code.charCodeAt(3);
    if (c >= 65 && c <= 90) return c - 64; // KeyA -> 1
  }
  if (code.length === 6 && code.startsWith("Digit")) {
    const c = code.charCodeAt(5);
    if (c >= 48 && c <= 57) return c - 21; // Digit0 -> 27
  }
  if (code.length >= 2 && code.charAt(0) === "F") {
    const n = parseInt(code.slice(1), 10);
    if (n >= 1 && n <= 12) return 36 + n;  // F1 -> 37
    if (n >= 13 && n <= 20) return 62 + n; // F13 -> 75
  }
  if (code.length >= 6 && code.startsWith("Numpad")) {
    const tail = code.slice(6);
    if (tail.length === 1) {
      const c = tail.charCodeAt(0);
      if (c >= 48 && c <= 57) return 83 + (c - 48); // Numpad0 -> 83
    }
    switch (tail) {
      case "Decimal": return 93;
      case "Enter": return 94;
      case "Add": return 95;
      case "Subtract": return 96;
      case "Multiply": return 97;
      case "Divide": return 98;
      case "Equal": return 99;
      case "Clear": return 100;
    }
  }
  switch (code) {
    case "ArrowUp": return 49;
    case "ArrowDown": return 50;
    case "ArrowLeft": return 51;
    case "ArrowRight": return 52;
    case "Space": return 53;
    case "Enter": case "NumpadEnter": return 54;
    case "Tab": return 55;
    case "Escape": return 56;
    case "Backspace": return 57;
    case "Delete": return 58;
    case "Home": return 59;
    case "End": return 60;
    case "PageUp": return 61;
    case "PageDown": return 62;
    case "Insert": return 63;
    case "Minus": return 64;
    case "Equal": return 65;
    case "BracketLeft": return 66;
    case "BracketRight": return 67;
    case "Backslash": return 68;
    case "Semicolon": return 69;
    case "Quote": return 70;
    case "Comma": return 71;
    case "Period": return 72;
    case "Slash": return 73;
    case "Backquote": return 74;
    default: return 0;
  }
}
function __perryEventMods(e) {
  return (e.metaKey ? 1 : 0) | (e.shiftKey ? 2 : 0) | (e.altKey ? 4 : 0) | (e.ctrlKey ? 8 : 0);
}
function __perryEnsureKbdInstalled() {
  if (__perryKbdInstalled) return;
  __perryKbdInstalled = true;
  // `keydown`/`keyup` update both held set and current modifier snapshot.
  // The DOM gives us modifier state on every event including modifier-only
  // presses (Shift down alone fires keydown with `Shift` code), so we don't
  // need a separate `flagsChanged`-equivalent listener.
  document.addEventListener("keydown", (e) => {
    __perryCurrentMods = __perryEventMods(e);
    const key = __perryCodeToKey(e.code);
    if (!key) return;
    __perryHeldKeys.add(key);
    const cb = __perryKeyDownCBs.get(__perryFocusedWidget) ?? __perryAppKeyDownCB;
    if (cb !== undefined) {
      callWasmClosure(cb, key, __perryCurrentMods, e.repeat ? 1 : 0);
    }
  });
  document.addEventListener("keyup", (e) => {
    __perryCurrentMods = __perryEventMods(e);
    const key = __perryCodeToKey(e.code);
    if (!key) return;
    __perryHeldKeys.delete(key);
    const cb = __perryKeyUpCBs.get(__perryFocusedWidget) ?? __perryAppKeyUpCB;
    if (cb !== undefined) {
      callWasmClosure(cb, key, __perryCurrentMods);
    }
  });
}
function perry_ui_widget_set_on_key_down(handle, callback) {
  __perryEnsureKbdInstalled();
  __perryKeyDownCBs.set(Number(handle), callback);
}
function perry_ui_widget_set_on_key_up(handle, callback) {
  __perryEnsureKbdInstalled();
  __perryKeyUpCBs.set(Number(handle), callback);
}
function perry_ui_app_set_on_key_down(callback) {
  __perryEnsureKbdInstalled();
  __perryAppKeyDownCB = callback;
}
function perry_ui_app_set_on_key_up(callback) {
  __perryEnsureKbdInstalled();
  __perryAppKeyUpCB = callback;
}
function perry_ui_focus_widget(handle) { __perryFocusedWidget = Number(handle); }
function perry_ui_blur_widget(handle) {
  if (__perryFocusedWidget === Number(handle)) __perryFocusedWidget = 0;
}
function perry_ui_is_key_down(keyCode) {
  __perryEnsureKbdInstalled();
  return __perryHeldKeys.has(Number(keyCode)) ? 1 : 0;
}
function perry_ui_current_modifiers() {
  __perryEnsureKbdInstalled();
  return __perryCurrentMods;
}

function perry_ui_register_global_hotkey(_key, _modifiers, _callback) {
  // Global hotkeys require OS-level hook APIs not available in a browser context.
}
function perry_ui_add_keyboard_shortcut(key, modifiers, callback) {
  document.addEventListener("keydown", (e) => {
    const mods = modifiers || 0;
    if ((mods & 1) && !e.metaKey) return; // Cmd
    if ((mods & 2) && !e.shiftKey) return;
    if ((mods & 4) && !e.altKey) return;
    if ((mods & 8) && !e.ctrlKey) return;
    if (e.key.toLowerCase() === (key || "").toLowerCase()) { e.preventDefault(); callWasmClosure(callback); }
  });
}

// ---------- Sheet ----------
function perry_ui_sheet_create(width, height, title) {
  const overlay = document.createElement("div");
  overlay.style.cssText = "position:fixed;top:0;left:0;width:100vw;height:100vh;background:rgba(0,0,0,0.3);display:none;justify-content:center;align-items:center;z-index:1000";
  const panel = document.createElement("div");
  panel.style.cssText = `background:white;border-radius:12px;padding:16px;width:${width||400}px;max-height:${height||300}px;overflow:auto`;
  if (title) { const t = document.createElement("h3"); t.textContent = title; panel.appendChild(t); }
  overlay.appendChild(panel); document.body.appendChild(overlay);
  overlay._panel = panel;
  return uiAlloc(overlay);
}
function perry_ui_sheet_present(sheetH) { const el = uiGet(sheetH); if (el) el.style.display = "flex"; }
function perry_ui_sheet_dismiss(sheetH) { const el = uiGet(sheetH); if (el) el.style.display = "none"; }

// ---------- Toolbar ----------
function perry_ui_toolbar_create() {
  const bar = document.createElement("div");
  bar.style.cssText = "display:flex;gap:8px;padding:4px 8px;background:#f5f5f5;border-bottom:1px solid #ddd";
  return uiAlloc(bar);
}
function perry_ui_toolbar_add_item(toolbarH, label, icon, callback) {
  const bar = uiGet(toolbarH); if (!bar) return;
  const btn = document.createElement("button"); btn.textContent = label || icon || "";
  btn.style.cssText = "border:none;background:transparent;padding:4px 8px;cursor:pointer";
  btn.addEventListener("click", () => callWasmClosure(callback));
  bar.appendChild(btn);
}
function perry_ui_toolbar_attach(toolbarH) {
  const bar = uiGet(toolbarH); if (!bar) return;
  const root = uiGetRoot(); root.insertBefore(bar, root.firstChild);
}

// ---------- Window ----------
function perry_ui_window_create(title, width, height) {
  const win = document.createElement("div");
  win.style.cssText = `position:fixed;top:50px;left:50px;width:${width||400}px;height:${height||300}px;background:white;border:1px solid #ccc;border-radius:8px;box-shadow:0 4px 16px rgba(0,0,0,0.2);overflow:hidden;display:flex;flex-direction:column;z-index:999`;
  const titleBar = document.createElement("div");
  titleBar.style.cssText = "padding:8px 12px;background:#f0f0f0;border-bottom:1px solid #ddd;cursor:move;font-weight:600;font-size:13px";
  titleBar.textContent = title || "";
  win.appendChild(titleBar);
  const body = document.createElement("div"); body.style.cssText = "flex:1 1 0%;overflow:auto;padding:8px";
  win.appendChild(body); win._body = body;
  document.body.appendChild(win);
  return uiAlloc(win);
}
function perry_ui_window_set_body(windowH, widgetH) {
  const win = uiGet(windowH), w = uiGet(widgetH);
  if (win && w && win._body) { win._body.innerHTML = ""; win._body.appendChild(w); }
}
function perry_ui_window_show(windowH) { const win = uiGet(windowH); if (win) win.style.display = "flex"; }
function perry_ui_window_close(windowH) { const win = uiGet(windowH); if (win) win.style.display = "none"; }

// ---------- App lifecycle ----------
function perry_ui_app_run() { /* In browser, app is already running */ }
function perry_ui_app_set_body(appH, rootH) {
  const app = uiGet(appH), root = uiGet(rootH);
  if (app && root) { app.innerHTML = ""; app.appendChild(root); }
}
function perry_ui_app_set_min_size(appH, w, h) { /* no-op in web */ }
function perry_ui_app_set_max_size(appH, w, h) { /* no-op in web */ }
function perry_ui_app_on_activate(callback) { document.addEventListener("visibilitychange", () => { if (!document.hidden) callWasmClosure(callback); }); }
function perry_ui_app_on_terminate(callback) { window.addEventListener("beforeunload", () => callWasmClosure(callback)); }
function perry_ui_app_set_timer(intervalMs, callback) { setInterval(() => callWasmClosure(callback), intervalMs); }

// ---------- System APIs ----------
function perry_system_open_url(url) { window.open(url, "_blank"); }
function perry_system_is_dark_mode() { return window.matchMedia?.("(prefers-color-scheme: dark)").matches ? 1 : 0; }
function perry_system_preferences_get(key) { return localStorage.getItem(key) || ""; }
function perry_system_preferences_set(key, value) { localStorage.setItem(key, value); }
// perry/system hapticPlay — Vibration API (no-op where unsupported, e.g. Safari).
function perry_system_haptic_play(type) {
  if (typeof navigator === "undefined" || typeof navigator.vibrate !== "function") return;
  const patterns = {
    success: 50, error: [50, 80, 50], warning: [30, 50, 30],
    light: 10, medium: 20, heavy: 40, click: 10, selection: 10,
    directionUp: 15, directionDown: 15, start: 25, stop: 25,
  };
  try { navigator.vibrate(patterns[type] ?? 10); } catch (e) { /* no-op */ }
}
// The form factor from the input device and the viewport: a touch screen narrower
// than a tablet is a "phone", a wider one a "pad", anything else "desktop".
function perry_get_device_idiom() {
  const touch = typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches;
  if (!touch) return "desktop";
  const width = Math.min(window.innerWidth || 0, (window.screen && window.screen.width) || Infinity);
  return width < 600 ? "phone" : "pad";
}
// The system share sheet where the browser has one (navigator.share), otherwise
// the URL goes to the clipboard.
function perry_system_share_url(url, title) {
  const text = String(url ?? "");
  if (typeof navigator !== "undefined" && typeof navigator.share === "function") {
    navigator.share(title ? { url: text, title: String(title) } : { url: text }).catch(() => {});
  } else if (typeof navigator !== "undefined" && navigator.clipboard) {
    navigator.clipboard.writeText(text).catch(() => {});
  }
}
// Remote push needs a Web Push subscription the page cannot create on its own, so
// the callback is never called: the app sees no device token, as on a device
// where the user declined notifications.
function perry_system_notification_register_remote(_callback) {}
function perry_system_keychain_save(key, value) { try { localStorage.setItem("__pk_" + key, value); } catch(e) {} }
function perry_system_keychain_get(key) { return localStorage.getItem("__pk_" + key) || ""; }
function perry_system_keychain_delete(key) { localStorage.removeItem("__pk_" + key); }
function perry_system_notification_send(title, body) {
  if ("Notification" in window && Notification.permission === "granted") new Notification(title, { body });
  else if ("Notification" in window) Notification.requestPermission().then(p => { if (p === "granted") new Notification(title, { body }); });
}

// Frame split (stub)
function perry_ui_frame_split_create() { return perry_ui_hstack_create(0); }
function perry_ui_frame_split_add_child(splitH, childH) { perry_ui_widget_add_child(splitH, childH); }

// ---------- Camera (issue #191) ----------
// Browser stubs. The Web target has no `getUserMedia`-backed live preview
// integrated yet, so these return sentinel values matching the documented
// contract: `cameraSampleColor` returns `-1` when no frame is available, the
// other setters are no-ops. User code calling `CameraView()` from a browser
// build resolves the symbol cleanly; on iOS/Android the same source compiles
// to the real AVCaptureSession / Camera2 backend.
function perry_ui_camera_create() {
  // Render a placeholder div so layout slots reserve space the same way
  // they would for a real preview. No camera permission is requested.
  const el = document.createElement("div");
  el.style.background = "#000";
  el.style.color = "#888";
  el.style.display = "flex";
  el.style.alignItems = "center";
  el.style.justifyContent = "center";
  el.style.minWidth = "200px";
  el.style.minHeight = "200px";
  el.textContent = "[camera preview not supported on web]";
  return uiAlloc(el);
}
function perry_ui_camera_start(_h) {}
function perry_ui_camera_stop(_h) {}
function perry_ui_camera_freeze(_h) {}
function perry_ui_camera_unfreeze(_h) {}
function perry_ui_camera_sample_color(_x, _y) { return -1; }
function perry_ui_camera_set_on_tap(_h, _cb) {}

// ---------- perry/media (issue #370) — HTML5 <audio> + Media Session API ----------
//
// Per-process player table. Index 0 is reserved (handles are 1-based).
// Each entry: { audio, state, duration, hasStarted, ended, onStateChange?, onTimeUpdate? }.
const PERRY_MEDIA_PLAYERS = [];
let PERRY_MEDIA_SESSION_WIRED = false;

function _perry_media_get(handle) {
  // handle arrives as a JS number (NaN-boxed values are decoded by mem_call before dispatch).
  if (typeof handle !== "number" || handle < 1) return null;
  return PERRY_MEDIA_PLAYERS[handle - 1] || null;
}

function _perry_media_flush_state(handle) {
  const e = _perry_media_get(handle);
  if (!e || e.onStateChange === undefined || e.onStateChange === null) return;
  try {
    callWasmClosure(e.onStateChange, e.state);
  } catch (err) { console.warn("perry/media onStateChange threw:", err); }
}

function _perry_media_flush_time(handle) {
  const e = _perry_media_get(handle);
  if (!e || e.onTimeUpdate === undefined || e.onTimeUpdate === null) return;
  const t = isFinite(e.audio.currentTime) ? e.audio.currentTime : 0;
  const d = isFinite(e.duration) ? e.duration : 0;
  try {
    callWasmClosure(e.onTimeUpdate, t, d);
  } catch (err) { console.warn("perry/media onTimeUpdate threw:", err); }
}

function _perry_media_first_live_handle() {
  for (let i = 0; i < PERRY_MEDIA_PLAYERS.length; i++) {
    if (PERRY_MEDIA_PLAYERS[i]) return i + 1;
  }
  return 0;
}

function _perry_media_wire_session() {
  if (PERRY_MEDIA_SESSION_WIRED) return;
  if (!('mediaSession' in navigator)) return;
  PERRY_MEDIA_SESSION_WIRED = true;
  try {
    navigator.mediaSession.setActionHandler('play', () => {
      const h = _perry_media_first_live_handle();
      if (h) perry_media_play(h);
    });
    navigator.mediaSession.setActionHandler('pause', () => {
      const h = _perry_media_first_live_handle();
      if (h) perry_media_pause(h);
    });
    navigator.mediaSession.setActionHandler('seekto', (details) => {
      const h = _perry_media_first_live_handle();
      if (h && typeof details.seekTime === "number") perry_media_seek(h, details.seekTime);
    });
    navigator.mediaSession.setActionHandler('seekforward', (details) => {
      const h = _perry_media_first_live_handle();
      if (!h) return;
      const e = _perry_media_get(h);
      if (!e) return;
      const skip = (details && details.seekOffset) || 10;
      perry_media_seek(h, (e.audio.currentTime || 0) + skip);
    });
    navigator.mediaSession.setActionHandler('seekbackward', (details) => {
      const h = _perry_media_first_live_handle();
      if (!h) return;
      const e = _perry_media_get(h);
      if (!e) return;
      const skip = (details && details.seekOffset) || 10;
      perry_media_seek(h, __Math.max(0, (e.audio.currentTime || 0) - skip));
    });
  } catch (err) { /* setActionHandler can throw on unsupported actions — ignore */ }
}

function perry_media_create_player(url) {
  const audio = new Audio(typeof url === "string" ? url : "");
  audio.preload = "auto";
  const entry = { audio, state: "loading", duration: 0, hasStarted: false, ended: false };
  PERRY_MEDIA_PLAYERS.push(entry);
  const handle = PERRY_MEDIA_PLAYERS.length; // 1-based
  audio.addEventListener('loadedmetadata', () => {
    entry.duration = isFinite(audio.duration) ? audio.duration : 0;
  });
  audio.addEventListener('canplay', () => {
    if (entry.state === 'loading') entry.state = 'ready';
    _perry_media_flush_state(handle);
  });
  audio.addEventListener('play', () => {
    entry.state = 'playing';
    _perry_media_flush_state(handle);
  });
  audio.addEventListener('playing', () => {
    entry.state = 'playing';
    _perry_media_flush_state(handle);
  });
  audio.addEventListener('pause', () => {
    if (entry.ended) return;
    entry.state = entry.hasStarted ? 'paused' : 'ready';
    _perry_media_flush_state(handle);
  });
  audio.addEventListener('ended', () => {
    entry.ended = true;
    entry.state = 'ended';
    _perry_media_flush_state(handle);
  });
  audio.addEventListener('error', () => {
    entry.state = 'error';
    _perry_media_flush_state(handle);
  });
  audio.addEventListener('waiting', () => {
    entry.state = 'loading';
    _perry_media_flush_state(handle);
  });
  audio.addEventListener('timeupdate', () => {
    // Belt-and-braces ended fallback (acroyear #351 comment) — Chromium /
    // Chromecast have historically dropped the `ended` event.
    if (entry.hasStarted && entry.duration > 0.25 && audio.currentTime >= entry.duration - 0.25 && !entry.ended) {
      entry.ended = true;
      entry.state = 'ended';
      _perry_media_flush_state(handle);
    }
    if (entry.state === 'playing' || entry.state === 'loading') {
      _perry_media_flush_time(handle);
    }
  });
  return handle;
}

function perry_media_play(handle) {
  const e = _perry_media_get(handle);
  if (!e) return;
  e.hasStarted = true;
  e.ended = false;
  const p = e.audio.play();
  if (p && typeof p.catch === "function") {
    p.catch(() => { e.state = 'error'; _perry_media_flush_state(handle); });
  }
}

function perry_media_pause(handle) {
  const e = _perry_media_get(handle);
  if (!e) return;
  e.audio.pause();
}

function perry_media_stop(handle) {
  const e = _perry_media_get(handle);
  if (!e) return;
  e.audio.pause();
  try { e.audio.currentTime = 0; } catch (_) { /* live stream */ }
  e.hasStarted = false;
  e.ended = false;
  e.state = 'ready';
  _perry_media_flush_state(handle);
}

function perry_media_seek(handle, seconds) {
  const e = _perry_media_get(handle);
  if (!e) return;
  const d = e.audio.duration;
  let target = Number(seconds) || 0;
  if (target < 0) target = 0;
  if (isFinite(d) && target > d) target = d;
  try { e.audio.currentTime = target; } catch (_) { /* live stream */ }
}

function perry_media_set_volume(handle, vol) {
  const e = _perry_media_get(handle);
  if (!e) return;
  let v = Number(vol);
  if (!isFinite(v)) v = 1;
  if (v < 0) v = 0;
  if (v > 1) v = 1;
  e.audio.volume = v;
}

function perry_media_set_rate(handle, rate) {
  const e = _perry_media_get(handle);
  if (!e) return;
  const r = Number(rate);
  if (!isFinite(r) || r <= 0) return;
  e.audio.playbackRate = r;
}

function perry_media_get_current_time(handle) {
  const e = _perry_media_get(handle);
  if (!e) return 0;
  return isFinite(e.audio.currentTime) ? e.audio.currentTime : 0;
}

function perry_media_get_duration(handle) {
  const e = _perry_media_get(handle);
  if (!e) return 0;
  return isFinite(e.duration) ? e.duration : 0;
}

function perry_media_get_state(handle) {
  const e = _perry_media_get(handle);
  return e ? e.state : "error";
}

function perry_media_is_playing(handle) {
  const e = _perry_media_get(handle);
  return (e && e.state === 'playing') ? 1 : 0;
}

function perry_media_on_state_change(handle, callback) {
  const e = _perry_media_get(handle);
  if (!e) return;
  // callback comes through mem_call as a decoded JS value — either a JS
  // function (closure) or a wasm-closure handle object {funcIdx, captures}.
  // Both shapes are handled by callWasmClosure.
  e.onStateChange = (callback === undefined || callback === null) ? null : callback;
}

function perry_media_on_time_update(handle, callback) {
  const e = _perry_media_get(handle);
  if (!e) return;
  e.onTimeUpdate = (callback === undefined || callback === null) ? null : callback;
}

function perry_media_set_now_playing(handle, title, artist, album, artworkUrl) {
  const e = _perry_media_get(handle);
  if (!e) return;
  if (!('mediaSession' in navigator)) return;
  try {
    const meta = {
      title: String(title || ""),
      artist: String(artist || ""),
      album: String(album || ""),
    };
    if (artworkUrl && typeof MediaMetadata !== "undefined") {
      meta.artwork = [{ src: String(artworkUrl) }];
    }
    navigator.mediaSession.metadata = (typeof MediaMetadata !== "undefined")
      ? new MediaMetadata(meta)
      : meta;
    _perry_media_wire_session();
  } catch (err) { console.warn("perry/media setNowPlaying:", err); }
}

function perry_media_destroy(handle) {
  const e = _perry_media_get(handle);
  if (!e) return;
  try { e.audio.pause(); } catch (_) {}
  try { e.audio.src = ""; } catch (_) {}
  e.onStateChange = null;
  e.onTimeUpdate = null;
  PERRY_MEDIA_PLAYERS[handle - 1] = null;
}

// ---------- perry/audio (issue #1867) — Web Audio API: low-latency SFX + buses ----------
//
// Distinct from perry/media (streaming + lock-screen). This is the game-audio path:
// preloaded PCM, voice pool, bus hierarchy, pitch/pan/fade/loop.
//
// Handle ranges (must match Apple impl):
//   Sound:      0x00000001..0x0FFFFFFF
//   PlaybackId: 0x10000001..0x1FFFFFFF
//   Bus:        0x20000001..0x2FFFFFFF
//   0 = master bus
const PERRY_AUDIO_SOUND_BASE = 0x00000000;
const PERRY_AUDIO_PLAYBACK_BASE = 0x10000000;
const PERRY_AUDIO_BUS_BASE = 0x20000000;
const PERRY_AUDIO_RANGE_MASK = 0xF0000000;

const PERRY_AUDIO_SOUNDS = [];     // index = (handle - 1)
const PERRY_AUDIO_PLAYBACKS = [];  // index = (handle - PERRY_AUDIO_PLAYBACK_BASE - 1)
const PERRY_AUDIO_BUSES = [];      // index 0 = master (handle 0 maps here too)

let PERRY_AUDIO_CTX = null;
let PERRY_AUDIO_MASTER_GAIN = null;
let PERRY_AUDIO_MASTER_BUS = null;
let PERRY_AUDIO_WARNED_AUTOPLAY = false;

function _perry_audio_ctx() {
  if (PERRY_AUDIO_CTX) return PERRY_AUDIO_CTX;
  try {
    const AC = window.AudioContext || window.webkitAudioContext;
    if (!AC) {
      console.warn("perry/audio: Web Audio API not available");
      return null;
    }
    PERRY_AUDIO_CTX = new AC();
    PERRY_AUDIO_MASTER_GAIN = PERRY_AUDIO_CTX.createGain();
    PERRY_AUDIO_MASTER_GAIN.gain.value = 1.0;
    PERRY_AUDIO_MASTER_GAIN.connect(PERRY_AUDIO_CTX.destination);
    // Master bus = index 0; handle 0 dereferences here.
    PERRY_AUDIO_MASTER_BUS = {
      name: "master",
      parent_id: -1,
      gainNode: PERRY_AUDIO_MASTER_GAIN,
      stored_volume: 1.0,
      muted: false,
      soloed: false,
      destroyed: false,
    };
    PERRY_AUDIO_BUSES[0] = PERRY_AUDIO_MASTER_BUS;
  } catch (err) {
    console.warn("perry/audio: failed to create AudioContext:", err);
  }
  return PERRY_AUDIO_CTX;
}

function _perry_audio_handle_kind(h) {
  const n = Number(h) >>> 0;
  if (n === 0) return "master";
  const range = n & PERRY_AUDIO_RANGE_MASK;
  if (range === PERRY_AUDIO_BUS_BASE) return "bus";
  if (range === PERRY_AUDIO_PLAYBACK_BASE) return "playback";
  return "sound";
}

function _perry_audio_get_sound(h) {
  const n = Number(h) >>> 0;
  if (n === 0 || (n & PERRY_AUDIO_RANGE_MASK) !== 0) return null;
  return PERRY_AUDIO_SOUNDS[n - 1] || null;
}
function _perry_audio_get_playback(h) {
  const n = Number(h) >>> 0;
  if ((n & PERRY_AUDIO_RANGE_MASK) !== PERRY_AUDIO_PLAYBACK_BASE) return null;
  return PERRY_AUDIO_PLAYBACKS[n - PERRY_AUDIO_PLAYBACK_BASE - 1] || null;
}
function _perry_audio_get_bus(h) {
  const n = Number(h) >>> 0;
  if (n === 0) return PERRY_AUDIO_MASTER_BUS;
  if ((n & PERRY_AUDIO_RANGE_MASK) !== PERRY_AUDIO_BUS_BASE) return null;
  return PERRY_AUDIO_BUSES[n - PERRY_AUDIO_BUS_BASE] || null;
}

function _perry_audio_resolve_url(path) {
  try {
    return new URL(String(path), document.baseURI).href;
  } catch (_) {
    return String(path);
  }
}

function _perry_audio_set_gain(gainParam, target, fadeMs) {
  if (!PERRY_AUDIO_CTX) return;
  const t = __Math.max(0, Number(target) || 0);
  const ms = Number(fadeMs) || 0;
  const now = PERRY_AUDIO_CTX.currentTime;
  try {
    gainParam.cancelScheduledValues(now);
    if (ms > 0) {
      const cur = gainParam.value;
      gainParam.setValueAtTime(cur, now);
      gainParam.linearRampToValueAtTime(t, now + ms / 1000);
    } else {
      gainParam.setValueAtTime(t, now);
    }
  } catch (err) {
    try { gainParam.value = t; } catch (_) {}
  }
}

function _perry_audio_start_voice(entry) {
  // Materialize an AudioBufferSourceNode for this playback entry.
  if (!PERRY_AUDIO_CTX || entry.stopped) return;
  const sound = entry.sound;
  if (!sound || !sound.audioBuffer) return;
  const bus = entry.bus || PERRY_AUDIO_MASTER_BUS;
  const src = PERRY_AUDIO_CTX.createBufferSource();
  src.buffer = sound.audioBuffer;
  src.loop = !!entry.loop;
  try { src.playbackRate.value = entry.rate; } catch (_) {}

  const voiceGain = PERRY_AUDIO_CTX.createGain();
  let tail = voiceGain;
  if (__Math.abs(entry.pan) > 1e-6 && typeof PERRY_AUDIO_CTX.createStereoPanner === "function") {
    const panner = PERRY_AUDIO_CTX.createStereoPanner();
    try { panner.pan.value = __Math.max(-1, __Math.min(1, entry.pan)); } catch (_) {}
    voiceGain.connect(panner);
    tail = panner;
    entry.pannerNode = panner;
  }
  tail.connect(bus.gainNode);
  src.connect(voiceGain);

  const now = PERRY_AUDIO_CTX.currentTime;
  if (entry.fadeInMs > 0) {
    voiceGain.gain.setValueAtTime(0, now);
    voiceGain.gain.linearRampToValueAtTime(entry.volume, now + entry.fadeInMs / 1000);
  } else {
    voiceGain.gain.setValueAtTime(entry.volume, now);
  }

  entry.source = src;
  entry.gain = voiceGain;
  entry.startedAt = now - (entry.pauseOffset || 0);
  entry.pauseOffset = entry.pauseOffset || 0;

  src.onended = () => {
    if (entry.suppressEnded) { entry.suppressEnded = false; return; }
    if (entry.stopped) return;
    entry.stopped = true;
    entry.ended = true;
    if (entry.onEnded) {
      try { callWasmClosure(entry.onEnded); }
      catch (err) { console.warn("perry/audio onEnded threw:", err); }
    }
  };

  try { src.start(0, entry.pauseOffset || 0); }
  catch (err) { console.warn("perry/audio start failed:", err); }
}

function _perry_audio_apply_solo_state() {
  // When any bus is soloed, mute all non-soloed non-ancestor non-master buses.
  if (!PERRY_AUDIO_CTX) return;
  const soloed = PERRY_AUDIO_BUSES.filter(b => b && !b.destroyed && b.soloed);
  for (let i = 1; i < PERRY_AUDIO_BUSES.length; i++) {
    const b = PERRY_AUDIO_BUSES[i];
    if (!b || b.destroyed) continue;
    let audible;
    if (soloed.length === 0) audible = !b.muted;
    else audible = b.soloed && !b.muted;
    _perry_audio_set_gain(b.gainNode.gain, audible ? b.stored_volume : 0, 0);
  }
}

function perry_audio_load_sound(path, busHandle, stream) {
  const ctx = _perry_audio_ctx();
  if (!ctx) return 0;
  const url = _perry_audio_resolve_url(path);
  const bus = _perry_audio_get_bus(busHandle) || PERRY_AUDIO_MASTER_BUS;
  const entry = {
    url,
    audioBuffer: null,
    default_volume: 1.0,
    default_bus: bus,
    pendingPlays: [],
    onLoaded: null,
    loaded: false,
    error: false,
    stream: !!Number(stream),
  };
  PERRY_AUDIO_SOUNDS.push(entry);
  const handle = PERRY_AUDIO_SOUNDS.length; // 1-based, within sound range
  fetch(url).then(r => {
    if (!r.ok) throw new Error("HTTP " + r.status);
    return r.arrayBuffer();
  }).then(ab => new Promise((resolve, reject) => {
    // decodeAudioData is older-API: pass callbacks for Safari compat.
    try {
      const p = ctx.decodeAudioData(ab, resolve, reject);
      if (p && typeof p.then === "function") p.then(resolve, reject);
    } catch (err) { reject(err); }
  })).then(buf => {
    entry.audioBuffer = buf;
    entry.loaded = true;
    // Flush queued plays.
    const queued = entry.pendingPlays;
    entry.pendingPlays = [];
    for (const voice of queued) {
      if (!voice.stopped) _perry_audio_start_voice(voice);
    }
    if (entry.onLoaded) {
      try { callWasmClosure(entry.onLoaded); }
      catch (err) { console.warn("perry/audio onLoaded threw:", err); }
    }
  }).catch(err => {
    entry.error = true;
    console.warn("perry/audio load failed for", url, err);
  });
  return handle;
}

function perry_audio_unload(soundHandle) {
  const s = _perry_audio_get_sound(soundHandle);
  if (!s) return;
  // Stop any live voices on this sound.
  for (let i = 0; i < PERRY_AUDIO_PLAYBACKS.length; i++) {
    const v = PERRY_AUDIO_PLAYBACKS[i];
    if (v && v.sound === s && !v.stopped) {
      try { v.suppressEnded = true; if (v.source) v.source.stop(); } catch (_) {}
      v.stopped = true;
    }
  }
  s.audioBuffer = null;
  s.pendingPlays = [];
  s.onLoaded = null;
  PERRY_AUDIO_SOUNDS[Number(soundHandle) - 1] = null;
}

function perry_audio_play(soundHandle, volume, loop_, rate, pan, fadeInMs) {
  const ctx = _perry_audio_ctx();
  if (!ctx) return 0;
  const sound = _perry_audio_get_sound(soundHandle);
  if (!sound) return 0;
  // Autoplay-policy: if context is suspended (first play before user gesture)
  // attempt resume; the browser will queue audio until the gesture arrives.
  if (ctx.state === "suspended") {
    const p = ctx.resume();
    if (p && typeof p.catch === "function") p.catch(() => {
      if (!PERRY_AUDIO_WARNED_AUTOPLAY) {
        PERRY_AUDIO_WARNED_AUTOPLAY = true;
        console.warn("perry/audio: AudioContext is suspended — first play must follow a user gesture (click/keydown).");
      }
    });
  }
  const vol = (Number(volume) >= 0) ? Number(volume) : sound.default_volume;
  const entry = {
    sound,
    bus: sound.default_bus,
    volume: vol,
    loop: Number(loop_) >= 0.5,
    rate: (Number(rate) > 0) ? Number(rate) : 1.0,
    pan: Number(pan) || 0,
    fadeInMs: __Math.max(0, Number(fadeInMs) || 0),
    source: null,
    gain: null,
    pannerNode: null,
    onEnded: null,
    stopped: false,
    ended: false,
    paused: false,
    pauseOffset: 0,
    startedAt: 0,
    suppressEnded: false,
  };
  PERRY_AUDIO_PLAYBACKS.push(entry);
  const handle = PERRY_AUDIO_PLAYBACK_BASE + PERRY_AUDIO_PLAYBACKS.length; // 1-based within playback range
  if (sound.loaded && sound.audioBuffer) {
    _perry_audio_start_voice(entry);
  } else if (!sound.error) {
    sound.pendingPlays.push(entry);
  } else {
    entry.stopped = true;
  }
  return handle;
}

function perry_audio_stop(handle, fadeOutMs) {
  const ctx = _perry_audio_ctx();
  if (!ctx) return;
  const ms = __Math.max(0, Number(fadeOutMs) || 0);
  const stopOne = (v) => {
    if (!v || v.stopped) return;
    if (ms > 0 && v.gain) {
      const now = ctx.currentTime;
      try {
        v.gain.gain.cancelScheduledValues(now);
        v.gain.gain.setValueAtTime(v.gain.gain.value, now);
        v.gain.gain.linearRampToValueAtTime(0, now + ms / 1000);
      } catch (_) {}
      v.stopped = true;
      setTimeout(() => {
        try { if (v.source) v.source.stop(); } catch (_) {}
      }, ms + 5);
    } else {
      v.stopped = true;
      try { if (v.source) v.source.stop(); } catch (_) {}
    }
  };
  const kind = _perry_audio_handle_kind(handle);
  if (kind === "playback") {
    stopOne(_perry_audio_get_playback(handle));
  } else if (kind === "sound") {
    const s = _perry_audio_get_sound(handle);
    if (s) {
      for (const v of PERRY_AUDIO_PLAYBACKS) if (v && v.sound === s) stopOne(v);
    }
  }
}

function perry_audio_pause(playbackHandle) {
  const ctx = _perry_audio_ctx();
  if (!ctx) return;
  const v = _perry_audio_get_playback(playbackHandle);
  if (!v || v.stopped || v.paused) return;
  // Web Audio source nodes can't pause — capture offset, stop, replay on resume.
  const elapsed = ctx.currentTime - v.startedAt;
  let offset = elapsed;
  if (v.sound && v.sound.audioBuffer && !v.loop) {
    offset = __Math.min(elapsed, v.sound.audioBuffer.duration);
  } else if (v.sound && v.sound.audioBuffer && v.loop) {
    offset = elapsed % v.sound.audioBuffer.duration;
  }
  v.pauseOffset = offset;
  v.paused = true;
  v.suppressEnded = true;
  try { if (v.source) v.source.stop(); } catch (_) {}
  v.source = null;
}

function perry_audio_resume(playbackHandle) {
  const ctx = _perry_audio_ctx();
  if (!ctx) return;
  const v = _perry_audio_get_playback(playbackHandle);
  if (!v || v.stopped || !v.paused) return;
  v.paused = false;
  // Don't re-apply fade-in on resume.
  const saved = v.fadeInMs;
  v.fadeInMs = 0;
  _perry_audio_start_voice(v);
  v.fadeInMs = saved;
}

function perry_audio_set_volume(handle, volume, fadeMs) {
  if (!PERRY_AUDIO_CTX) return;
  const v = __Math.max(0, Number(volume) || 0);
  const kind = _perry_audio_handle_kind(handle);
  if (kind === "playback") {
    const p = _perry_audio_get_playback(handle);
    if (p && p.gain) {
      p.volume = v;
      _perry_audio_set_gain(p.gain.gain, v, fadeMs);
    } else if (p) {
      p.volume = v;
    }
  } else if (kind === "bus" || kind === "master") {
    const b = _perry_audio_get_bus(handle);
    if (b) {
      b.stored_volume = v;
      if (!b.muted) _perry_audio_set_gain(b.gainNode.gain, v, fadeMs);
    }
  } else if (kind === "sound") {
    const s = _perry_audio_get_sound(handle);
    if (s) s.default_volume = v;
  }
}

function perry_audio_set_rate(playbackHandle, rate) {
  const v = _perry_audio_get_playback(playbackHandle);
  if (!v) return;
  const r = Number(rate);
  if (!isFinite(r) || r <= 0) return;
  v.rate = r;
  if (v.source) {
    try { v.source.playbackRate.value = r; } catch (_) {}
  }
}

function perry_audio_set_pan(playbackHandle, pan) {
  const ctx = _perry_audio_ctx();
  if (!ctx) return;
  const v = _perry_audio_get_playback(playbackHandle);
  if (!v) return;
  const p = __Math.max(-1, __Math.min(1, Number(pan) || 0));
  v.pan = p;
  if (v.pannerNode) {
    try { v.pannerNode.pan.value = p; } catch (_) {}
  } else if (v.source && v.gain && typeof ctx.createStereoPanner === "function") {
    // Insert a panner mid-flight: voiceGain → panner → bus.
    try {
      const panner = ctx.createStereoPanner();
      panner.pan.value = p;
      v.gain.disconnect();
      v.gain.connect(panner);
      panner.connect((v.bus || PERRY_AUDIO_MASTER_BUS).gainNode);
      v.pannerNode = panner;
    } catch (err) { console.warn("perry/audio setPan:", err); }
  }
}

function perry_audio_fade_in(playbackHandle, durationMs, toVol) {
  const v = _perry_audio_get_playback(playbackHandle);
  if (!v || !v.gain) return;
  const t = Number(toVol);
  const target = (isFinite(t) && t >= 0) ? t : v.volume;
  v.volume = target;
  _perry_audio_set_gain(v.gain.gain, target, durationMs);
}

function perry_audio_fade_out(playbackHandle, durationMs) {
  perry_audio_stop(playbackHandle, durationMs);
}

function perry_audio_crossfade(fromHandle, toHandle, durationMs) {
  const ms = __Math.max(0, Number(durationMs) || 0);
  const from = _perry_audio_get_playback(fromHandle);
  const to = _perry_audio_get_playback(toHandle);
  if (from && from.gain) _perry_audio_set_gain(from.gain.gain, 0, ms);
  if (to && to.gain) _perry_audio_set_gain(to.gain.gain, to.volume || 1.0, ms);
  if (from) {
    from.stopped = true;
    const ctx = _perry_audio_ctx();
    setTimeout(() => { try { if (from.source) from.source.stop(); } catch (_) {} }, ms + 5);
  }
}

function perry_audio_create_bus(name, parentBus) {
  const ctx = _perry_audio_ctx();
  if (!ctx) return 0;
  const parent = _perry_audio_get_bus(parentBus) || PERRY_AUDIO_MASTER_BUS;
  const gainNode = ctx.createGain();
  gainNode.gain.value = 1.0;
  gainNode.connect(parent.gainNode);
  const entry = {
    name: String(name || ""),
    parent_id: parent === PERRY_AUDIO_MASTER_BUS ? 0 : PERRY_AUDIO_BUSES.indexOf(parent),
    gainNode,
    stored_volume: 1.0,
    muted: false,
    soloed: false,
    destroyed: false,
  };
  // Index 0 reserved for master; user buses start at index 1.
  if (PERRY_AUDIO_BUSES.length === 0) PERRY_AUDIO_BUSES[0] = PERRY_AUDIO_MASTER_BUS;
  PERRY_AUDIO_BUSES.push(entry);
  const idx = PERRY_AUDIO_BUSES.length - 1;
  return PERRY_AUDIO_BUS_BASE + idx;
}

function perry_audio_destroy_bus(busHandle) {
  const b = _perry_audio_get_bus(busHandle);
  if (!b || b === PERRY_AUDIO_MASTER_BUS) return;
  try { b.gainNode.disconnect(); } catch (_) {}
  b.destroyed = true;
}

function perry_audio_mute_bus(busHandle, muted) {
  const b = _perry_audio_get_bus(busHandle);
  if (!b) return;
  const m = Number(muted) >= 0.5;
  b.muted = m;
  _perry_audio_apply_solo_state();
  if (!m && !PERRY_AUDIO_BUSES.some(x => x && x.soloed)) {
    _perry_audio_set_gain(b.gainNode.gain, b.stored_volume, 0);
  } else if (m) {
    _perry_audio_set_gain(b.gainNode.gain, 0, 0);
  }
}

function perry_audio_solo_bus(busHandle, soloed) {
  const b = _perry_audio_get_bus(busHandle);
  if (!b || b === PERRY_AUDIO_MASTER_BUS) return;
  b.soloed = Number(soloed) >= 0.5;
  _perry_audio_apply_solo_state();
}

function perry_audio_set_master_volume(volume, fadeMs) {
  if (!_perry_audio_ctx()) return;
  const v = __Math.max(0, Number(volume) || 0);
  PERRY_AUDIO_MASTER_BUS.stored_volume = v;
  _perry_audio_set_gain(PERRY_AUDIO_MASTER_GAIN.gain, v, fadeMs);
}

function perry_audio_suspend() {
  if (!PERRY_AUDIO_CTX) return;
  try { PERRY_AUDIO_CTX.suspend(); } catch (_) {}
}

function perry_audio_resume_all() {
  const ctx = _perry_audio_ctx();
  if (!ctx) return;
  const p = ctx.resume();
  if (p && typeof p.catch === "function") p.catch(() => {
    if (!PERRY_AUDIO_WARNED_AUTOPLAY) {
      PERRY_AUDIO_WARNED_AUTOPLAY = true;
      console.warn("perry/audio: resumeAll() rejected — must be called from a user gesture.");
    }
  });
}

function perry_audio_is_playing(handle) {
  const kind = _perry_audio_handle_kind(handle);
  if (kind === "playback") {
    const v = _perry_audio_get_playback(handle);
    return (v && !v.stopped && !v.paused) ? 1 : 0;
  }
  if (kind === "sound") {
    const s = _perry_audio_get_sound(handle);
    if (!s) return 0;
    for (const v of PERRY_AUDIO_PLAYBACKS) {
      if (v && v.sound === s && !v.stopped && !v.paused) return 1;
    }
    return 0;
  }
  return 0;
}

function perry_audio_get_duration(soundHandle) {
  const s = _perry_audio_get_sound(soundHandle);
  if (!s || !s.audioBuffer) return 0;
  return s.audioBuffer.duration;
}

function perry_audio_get_position(playbackHandle) {
  const ctx = _perry_audio_ctx();
  if (!ctx) return 0;
  const v = _perry_audio_get_playback(playbackHandle);
  if (!v) return 0;
  if (v.paused) return v.pauseOffset || 0;
  if (v.stopped) return 0;
  const elapsed = ctx.currentTime - v.startedAt;
  if (v.sound && v.sound.audioBuffer) {
    const d = v.sound.audioBuffer.duration;
    if (v.loop && d > 0) return elapsed % d;
    return __Math.min(elapsed, d);
  }
  return elapsed;
}

function perry_audio_on_ended(playbackHandle, callback) {
  const v = _perry_audio_get_playback(playbackHandle);
  if (!v) return;
  v.onEnded = (callback === undefined || callback === null) ? null : callback;
}

function perry_audio_on_loaded(soundHandle, callback) {
  const s = _perry_audio_get_sound(soundHandle);
  if (!s) return;
  const cb = (callback === undefined || callback === null) ? null : callback;
  if (s.loaded && cb) {
    // Already loaded — fire on next microtask.
    Promise.resolve().then(() => {
      try { callWasmClosure(cb); }
      catch (err) { console.warn("perry/audio onLoaded threw:", err); }
    });
    return;
  }
  s.onLoaded = cb;
}

// ---------- UI Dispatch table (maps bridge function names to implementations) ----------
const __perryUiDispatch = {
  __proto__: null,
  // Widget creation
  perry_ui_app_create, perry_ui_vstack_create, perry_ui_hstack_create, perry_ui_zstack_create,
  perry_ui_text_create, perry_ui_button_create, perry_ui_textfield_create, perry_ui_securefield_create,
  perry_ui_toggle_create, perry_ui_toggle_set_state, perry_ui_slider_create, perry_ui_scrollview_create, perry_ui_spacer_create,
  perry_ui_divider_create, perry_ui_progressview_create, perry_ui_image_create, perry_ui_picker_create,
  perry_ui_wheel_picker_create,
  perry_ui_form_create, perry_ui_section_create, perry_ui_navigationstack_create, perry_ui_canvas_create,
  perry_ui_disclosure_create,
  perry_ui_bloomview_create, perry_ui_bloomview_get_hwnd,
  perry_ui_lazyvstack_create, perry_ui_lazyvstack_update, perry_ui_table_create,
  perry_ui_table_set_column_header, perry_ui_table_set_column_width,
  perry_ui_table_update_row_count, perry_ui_table_set_on_row_select, perry_ui_table_get_selected_row,
  perry_ui_textarea_create, perry_ui_textarea_set_string, perry_ui_textarea_get_string,
  perry_ui_date_picker_create, perry_ui_date_picker_set_date, perry_ui_date_picker_get_selected_date,
  perry_ui_vstack_create_with_insets, perry_ui_hstack_create_with_insets,
  // Child management
  perry_ui_widget_add_child, perry_ui_widget_remove_all_children,
  perry_ui_widget_remove_child, perry_ui_widget_reorder_child,
  perry_ui_widget_add_overlay, perry_ui_widget_set_overlay_frame,
  // Styling
  perry_ui_set_background, perry_ui_set_foreground, perry_ui_set_font_size, perry_ui_set_font_weight,
  perry_ui_text_set_font_weight,
  perry_ui_set_font_family, perry_ui_set_padding, perry_ui_set_frame, perry_ui_set_corner_radius,
  perry_ui_set_border, perry_ui_set_opacity, perry_ui_set_enabled, perry_ui_set_tooltip,
  perry_ui_widget_set_accessibility_label, perry_ui_label_create,
  perry_ui_set_control_size, perry_ui_set_widget_hidden, perry_ui_widget_set_background_gradient,
  perry_ui_widget_set_shadow,
  perry_ui_widget_set_border_color, perry_ui_widget_set_border_width,
  perry_ui_text_set_decoration,
  perry_ui_textfield_set_borderless, perry_ui_stack_set_alignment,
  perry_ui_widget_set_max_width, perry_ui_widget_set_width, perry_ui_widget_set_height, perry_ui_widget_set_hugging,
  perry_ui_widget_match_parent_width, perry_ui_widget_match_parent_height,
  perry_ui_widget_set_edge_insets, perry_ui_stack_set_detaches_hidden, perry_ui_stack_set_distribution,
  perry_ui_widget_set_context_menu,
  // Animations
  perry_ui_animate_opacity, perry_ui_animate_position,
  // #1546: showToast on web
  perry_ui_show_toast,
  // #1865: display-link callbacks (requestAnimationFrame)
  perry_ui_on_frame, perry_ui_cancel_frame,
  // Events
  perry_ui_set_on_click, perry_ui_set_on_hover, perry_ui_set_on_double_click,
  perry_ui_widget_set_on_click,
  // State
  perry_ui_state_create, perry_ui_state_get, perry_ui_state_set,
  perry_ui_state_on_change, perry_ui_state_bind_text, perry_ui_state_bind_text_numeric,
  perry_ui_state_bind_slider, perry_ui_state_bind_toggle, perry_ui_state_bind_visibility,
  perry_ui_state_bind_foreach, perry_ui_state_bind_textfield,
  // Keyed state + setText (issue #1392 — state_desugar synthetic API)
  perry_ui_set_text, perry_ui_state_init, perry_ui_state_get_keyed, perry_ui_state_set_keyed,
  perry_ui_foreach_register, perry_ui_navstack_register_route,
  // Text/Button/TextField ops
  perry_ui_text_set_string, perry_ui_text_set_selectable, perry_ui_text_set_wraps, perry_ui_text_set_color,
  perry_ui_text_set_letter_spacing, perry_ui_text_set_line_height,
  perry_ui_text_set_text_alignment, perry_ui_text_set_number_of_lines,
  perry_ui_button_set_bordered, perry_ui_button_set_title, perry_ui_button_set_text_color,
  perry_ui_button_set_image, perry_ui_button_set_content_tint_color, perry_ui_button_set_image_position,
  perry_ui_textfield_focus, perry_ui_textfield_set_string, perry_ui_textfield_get_string,
  perry_ui_textfield_blur_all, perry_ui_textfield_set_on_submit, perry_ui_textfield_set_on_focus,
  perry_ui_textfield_set_input_type,
  // ScrollView
  perry_ui_scrollview_set_child, perry_ui_scrollview_scroll_to,
  perry_ui_scrollview_get_offset, perry_ui_scrollview_set_offset,
  // Canvas
  perry_ui_canvas_fill_rect, perry_ui_canvas_stroke_rect, perry_ui_canvas_clear_rect,
  perry_ui_canvas_set_fill_color, perry_ui_canvas_set_stroke_color,
  perry_ui_canvas_begin_path, perry_ui_canvas_move_to, perry_ui_canvas_line_to,
  perry_ui_canvas_arc, perry_ui_canvas_close_path, perry_ui_canvas_fill, perry_ui_canvas_stroke,
  perry_ui_canvas_set_line_width, perry_ui_canvas_fill_text, perry_ui_canvas_set_font,
    perry_ui_canvas_draw_image,
  perry_ui_canvas_fill_gradient,
  // Navigation
  perry_ui_navstack_push, perry_ui_navstack_pop,
  perry_ui_link_create, perry_ui_router_navigate, perry_ui_router_on_change, perry_ui_router_current_path,
  // Picker
  perry_ui_picker_add_item, perry_ui_picker_set_selected, perry_ui_picker_get_selected,
  perry_ui_wheel_picker_add_item, perry_ui_wheel_picker_set_selected, perry_ui_wheel_picker_get_selected,
  perry_ui_radio_group_create, perry_ui_radio_group_add_item,
  perry_ui_radio_group_set_selected, perry_ui_radio_group_get_selected,
  // Image
  perry_ui_image_create_symbol, perry_ui_image_create_url,
    perry_ui_load_image, perry_ui_image_set_size, perry_ui_image_set_tint,
  // ProgressView
  perry_ui_progressview_set_value,
  // Menu
  perry_ui_menu_create, perry_ui_menu_add_item, perry_ui_menu_add_item_with_shortcut,
  perry_ui_menu_add_separator, perry_ui_menu_add_submenu, perry_ui_menu_add_standard_action, perry_ui_menu_clear,
  perry_ui_menubar_create, perry_ui_menubar_add_menu, perry_ui_menubar_attach,
  // Clipboard
  perry_ui_clipboard_read, perry_ui_clipboard_write,
  // Dialog
  perry_ui_open_file_dialog, perry_ui_open_folder_dialog, perry_ui_save_file_dialog, perry_ui_alert,
  perry_ui_open_file_dialog_data,
  // Keyboard
  perry_ui_register_global_hotkey, perry_ui_add_keyboard_shortcut,
  perry_ui_widget_set_on_key_down, perry_ui_widget_set_on_key_up,
  perry_ui_app_set_on_key_down, perry_ui_app_set_on_key_up,
  perry_ui_focus_widget, perry_ui_blur_widget, perry_ui_is_key_down,
  perry_ui_current_modifiers,
  // Sheet
  perry_ui_sheet_create, perry_ui_sheet_present, perry_ui_sheet_dismiss,
  // Toolbar
  perry_ui_toolbar_create, perry_ui_toolbar_add_item, perry_ui_toolbar_attach,
  // Window
  perry_ui_window_create, perry_ui_window_set_body, perry_ui_window_show, perry_ui_window_close,
  // App lifecycle
  perry_ui_app_run, perry_ui_app_set_body, perry_ui_app_set_min_size, perry_ui_app_set_max_size,
  perry_ui_app_on_activate, perry_ui_app_on_terminate, perry_ui_app_set_timer,
  // System
  perry_system_open_url, perry_system_is_dark_mode, perry_system_preferences_get,
  perry_system_preferences_set, perry_system_haptic_play,
  perry_get_device_idiom, perry_system_share_url, perry_system_notification_register_remote,
  perry_system_keychain_save, perry_system_keychain_get,
  perry_system_keychain_delete, perry_system_notification_send,
  // Frame split
  perry_ui_frame_split_create, perry_ui_frame_split_add_child,
  // Camera (issue #191) — browser stubs
  perry_ui_camera_create, perry_ui_camera_start, perry_ui_camera_stop,
  perry_ui_camera_freeze, perry_ui_camera_unfreeze,
  perry_ui_camera_sample_color, perry_ui_camera_set_on_tap,
  // Media (issue #370) — HTML5 <audio> + Media Session API
  perry_media_create_player, perry_media_play, perry_media_pause, perry_media_stop,
  perry_media_seek, perry_media_set_volume, perry_media_set_rate,
  perry_media_get_current_time, perry_media_get_duration, perry_media_get_state,
  perry_media_is_playing, perry_media_on_state_change, perry_media_on_time_update,
  perry_media_set_now_playing, perry_media_destroy,
  // Audio (issue #1867) — Web Audio API: low-latency SFX + buses
  perry_audio_load_sound, perry_audio_unload, perry_audio_play, perry_audio_stop,
  perry_audio_pause, perry_audio_resume, perry_audio_set_volume, perry_audio_set_rate,
  perry_audio_set_pan, perry_audio_fade_in, perry_audio_fade_out, perry_audio_crossfade,
  perry_audio_create_bus, perry_audio_destroy_bus, perry_audio_mute_bus, perry_audio_solo_bus,
  perry_audio_set_master_volume, perry_audio_suspend, perry_audio_resume_all,
  perry_audio_is_playing, perry_audio_get_duration, perry_audio_get_position,
  perry_audio_on_ended, perry_audio_on_loaded,
};

// Also expose as __perryUi for JS async function context
const __perryUi = __perryUiDispatch;

// Unified method dispatch for class_call_N imports.
// Class methods precede host methods, then UI widget/state methods.
// When called from mem_call, obj and args are plain JS values (decoded by __bitsToJsValue).
const __uiMethodMap = {
  addChild: "perry_ui_widget_add_child", removeAllChildren: "perry_ui_widget_remove_all_children",
  setBackground: "perry_ui_set_background", setForeground: "perry_ui_set_foreground",
  setFontSize: "perry_ui_set_font_size", setFontWeight: "perry_ui_set_font_weight",
  setFontFamily: "perry_ui_set_font_family", setPadding: "perry_ui_set_padding",
  setFrame: "perry_ui_set_frame", setCornerRadius: "perry_ui_set_corner_radius",
  setBorder: "perry_ui_set_border", setOpacity: "perry_ui_set_opacity",
  setEnabled: "perry_ui_set_enabled", setTooltip: "perry_ui_set_tooltip",
  setControlSize: "perry_ui_set_control_size",
  animateOpacity: "perry_ui_animate_opacity", animatePosition: "perry_ui_animate_position",
  setOnClick: "perry_ui_set_on_click", setOnHover: "perry_ui_set_on_hover",
  setOnDoubleClick: "perry_ui_set_on_double_click",
  get: "perry_ui_state_get", set: "perry_ui_state_set",
  create: "perry_ui_state_create",
  bindText: "perry_ui_state_bind_text", bindTextNumeric: "perry_ui_state_bind_text_numeric",
  bindSlider: "perry_ui_state_bind_slider", bindToggle: "perry_ui_state_bind_toggle",
  bindVisibility: "perry_ui_state_bind_visibility", bindForEach: "perry_ui_state_bind_foreach",
  onChange: "perry_ui_state_on_change",
  setString: "perry_ui_text_set_string", setSelectable: "perry_ui_text_set_selectable",
  setBordered: "perry_ui_button_set_bordered", setTitle: "perry_ui_button_set_title",
  setTextColor: "perry_ui_button_set_text_color", setImage: "perry_ui_button_set_image",
  fillRect: "perry_ui_canvas_fill_rect", strokeRect: "perry_ui_canvas_stroke_rect",
  clearRect: "perry_ui_canvas_clear_rect", fillGradient: "perry_ui_canvas_fill_gradient", setFillColor: "perry_ui_canvas_set_fill_color",
  setStrokeColor: "perry_ui_canvas_set_stroke_color", beginPath: "perry_ui_canvas_begin_path",
  moveTo: "perry_ui_canvas_move_to", lineTo: "perry_ui_canvas_line_to",
  arc: "perry_ui_canvas_arc", closePath: "perry_ui_canvas_close_path",
  fill: "perry_ui_canvas_fill", stroke: "perry_ui_canvas_stroke",
  setLineWidth: "perry_ui_canvas_set_line_width", fillText: "perry_ui_canvas_fill_text",
  setFont: "perry_ui_canvas_set_font", drawImage: "perry_ui_canvas_draw_image",
  setChild: "perry_ui_scrollview_set_child", focus: "perry_ui_textfield_focus",
  setWidth: "perry_ui_widget_set_width", setHeight: "perry_ui_widget_set_height",
  matchParentWidth: "perry_ui_widget_match_parent_width",
  matchParentHeight: "perry_ui_widget_match_parent_height",
  setHidden: "perry_ui_set_widget_hidden",
  setEdgeInsets: "perry_ui_widget_set_edge_insets",
  setShadow: "perry_ui_widget_set_shadow",
  run: "perry_ui_app_run", setBody: "perry_ui_app_set_body",
  addOverlay: "perry_ui_widget_add_overlay",
};

function __callHostFunction(fn, args, receiver = undefined) {
  try {
    return __reflectApply(fn, receiver, __classMethodFns.has(fn) ? args : __hostArgs(fn, args, receiver));
  } catch (error) {
    if (tryDepth === 0) throw error;
    currentException = error;
    return undefined;
  }
}

// `new fn(...args)` for a host constructor, with the same argument and exception
// handling as __callHostFunction.
function __constructHostFunction(fn, args) {
  try {
    if ((fn === Map || fn === WeakMap) && args[0] != null) {
      const m = new fn();
      __addMapEntries(m, args[0]);
      return m;
    }
    return Reflect.construct(fn, __perryClassCtors.has(fn) ? args : args.map(__hostCallback));
  } catch (error) {
    if (tryDepth === 0) throw error;
    currentException = error;
    return undefined;
  }
}

const hostCallbacks = new WeakMap();

// A descriptor whose accessors the host can call. A Perry closure is not callable by
// the host, so its accessor runs it with the receiver as `this`. The descriptor is
// copied, reading its fields once in ToPropertyDescriptor's order, so the caller's
// descriptor stays as it is.
function __hostDescriptor(desc) {
  // A primitive descriptor throws the host's TypeError before a later descriptor is read.
  if (!__holdsProperties(desc)) return Object.defineProperty({}, 'x', desc);
  const copy = Object.create(null);
  for (const field of ['enumerable', 'configurable', 'value', 'writable', 'get', 'set']) {
    if (!(field in desc)) continue;
    const v = desc[field];
    if (field === 'get' || field === 'set') {
      // An uncallable accessor throws the host's TypeError before a later field is read.
      if (v !== undefined && typeof v !== 'function' && !__isPerryClosure(v)) Object.defineProperty({}, field, { [field]: v });
      copy[field] = __hostAccessor(v);
    } else copy[field] = v;
  }
  // A mixed data and accessor descriptor throws the host's TypeError before a later
  // descriptor is read.
  if (('get' in copy || 'set' in copy) && ('value' in copy || 'writable' in copy)) Object.defineProperty({}, 'x', copy);
  return copy;
}

// One wrapper per closure, so redefining a non-configurable accessor with the same
// closure is a no-op, as it is for a host function.
const hostAccessors = new WeakMap();
// The reverse map, so a descriptor reads back the closure that defined it.
const hostAccessorClosures = new WeakMap();
function __hostAccessor(v) {
  if (!__isPerryClosure(v)) return v;
  let fn = hostAccessors.get(v);
  if (!fn) {
    fn = function (...args) {
      const result = __callClosureMethod(v, this, args);
      __memDispatch.propagate_exception(true);
      return result;
    };
    hostAccessors.set(v, fn);
    hostAccessorClosures.set(fn, v);
  }
  return fn;
}

// A descriptor map of `__hostDescriptor` copies; the caller's map stays as it is.
function __hostDescriptors(props) {
  if (!__holdsProperties(props)) return props;
  const descs = Object.create(null);
  for (const key of Reflect.ownKeys(props)) {
    if (!__reflectApply(Object.prototype.propertyIsEnumerable, props, [key])) continue;
    descs[key] = __hostDescriptor(props[key]);
  }
  return descs;
}

// A property key the host converts itself. Perry closures are not callable by the host,
// so an object key is handed over as a view whose conversion methods run them.
function __hostKey(key) {
  if (!__holdsProperties(key)) return key;
  const method = (name) => {
    const fn = __hostAccessor(key[name]);
    return typeof fn === 'function' ? (...args) => __reflectApply(fn, key, args) : fn;
  };
  return {
    __proto__: null,
    get [Symbol.toPrimitive]() { return method(Symbol.toPrimitive); },
    get toString() { return method('toString'); },
    get valueOf() { return method('valueOf'); },
  };
}

const __hostKeyFns = new Set([Object.prototype.hasOwnProperty, Object.prototype.propertyIsEnumerable]);
const __intrinsicCall = Function.prototype.call;
const __intrinsicApply = Function.prototype.apply;
// The arguments of a host function; a property key argument goes through `__hostKey`. Only
// the first `callbacks` arguments are callbacks the host calls.
function __hostArgs(fn, args, receiver, callbacks = args.length) {
  const hostArgs = args.map((a, i) => i < callbacks ? __hostCallback(a) : a);
  if (__hostKeyFns.has(fn)) hostArgs[0] = __hostKey(args[0]);
  else if (__hostKeyFns.has(receiver)) {
    if (fn === __intrinsicCall) hostArgs[1] = __hostKey(args[1]);
    else if (fn === __intrinsicApply && Array.isArray(args[1])) {
      // Read as `apply` reads it: by index, not through the list's own `map`.
      const list = args[1];
      hostArgs[1] = __hostArgs(receiver, Array.from({ length: list.length }, (_, i) => list[i]));
    }
  }
  return hostArgs;
}

// Host APIs require a stable function identity for Perry closure objects.
function __hostCallback(value) {
  if (!__isPerryClosure(value)) return value;
  if (!hostCallbacks.has(value)) {
    // Strict, so a host call without a receiver has an undefined `this`.
    hostCallbacks.set(value, __withKindProto(function () {
      'use strict';
      const result = __callClosureMethod(value, this, [...arguments]);
      __memDispatch.propagate_exception(true);
      return result;
    }, __PerryClosure.protoKindOf(value)));
  }
  return hostCallbacks.get(value);
}

// One function per (class, method name), so a method read twice is the same value
// (`o.m === o.m`). It runs the implementation `cls` defines, with the `this` it is
// called with, as a JS method does (`f.call(other)` still runs this class's `m`).
// `funcIdx` / `captures` make it a closure to the callback consumers (`arr.map(o.m)`),
// which call it with an undefined `this`, as JS does for a detached method.
// A method of a class-expression evaluation (`evaluation`, see __classCtor) is one
// value per evaluation and runs in that evaluation's environment whatever its `this`.
const __classMethodValues = new Map();
const __classMethodFns = new WeakSet();
// A closure is not a host function, so it inherits Function.prototype's methods but
// cannot use its call / apply / bind / toString, which need a callable receiver: these
// stand in for them, and `instanceof Function` holds for a closure as for a function.
// ToLength: a negative or NaN length is 0, a huge one throws when the list is made.
function __toLength(v) {
  const n = Math.trunc(Number(v)) || 0;
  return n <= 0 ? 0 : Math.min(n, Number.MAX_SAFE_INTEGER);
}
function __closureReceiverCheck(fn, method) {
  if (!__isPerryClosure(fn)) {
    throw new TypeError(`Function.prototype.${method} called on a value that is not a function`);
  }
}
// `new` on a closure (from a bound function): an object on the closure's `prototype`,
// unless the closure returns an object.
function __constructClosure(closure, args) {
  const proto = closure.prototype;
  const self = Object.create(proto !== null && typeof proto === 'object' ? proto : Object.prototype);
  const result = __callClosureMethod(closure, self, args);
  return result !== null && (typeof result === 'object' || typeof result === 'function') ? result : self;
}
Object.setPrototypeOf(__PerryClosure.prototype, Function.prototype);
for (const [key, value] of Object.entries({
  call(thisArg, ...args) {
    __closureReceiverCheck(this, 'call');
    return __callClosureMethod(this, thisArg, args);
  },
  apply(thisArg, list) {
    __closureReceiverCheck(this, 'apply');
    if (list !== null && list !== undefined && typeof list !== 'object' && typeof list !== 'function') {
      throw new TypeError('CreateListFromArrayLike called on non-object');
    }
    return __callClosureMethod(this, thisArg, list == null ? [] : Array.from({ length: __toLength(list.length) }, (_, i) => list[i]));
  },
  // There is no source text to give back: a native function's form, with the name.
  toString() {
    __closureReceiverCheck(this, 'toString');
    return `function ${typeof this.name === 'string' ? this.name : ''}() { [native code] }`;
  },
  bind(thisArg, ...bound) {
    __closureReceiverCheck(this, 'bind');
    const target = this;
    const fn = function (...args) {
      if (!new.target) return __callClosureMethod(target, thisArg, [...bound, ...args]);
      if (!__PerryClosure.isConstructor(target)) throw new TypeError(`${fn.name} is not a constructor`);
      return __constructClosure(target, [...bound, ...args]);
    };
    const length = typeof target.length === 'number' ? Math.max(0, target.length - bound.length) : 0;
    Object.defineProperty(fn, 'length', { value: length, configurable: true });
    Object.defineProperty(fn, 'name', {
      value: `bound ${typeof target.name === 'string' ? target.name : ''}`,
      configurable: true,
    });
    __classMethodFns.add(fn);
    return fn;
  },
})) {
  // They take Perry values as a compiled method does (see __jsMethodInvoke).
  __classMethodFns.add(value);
  Object.defineProperty(__PerryClosure.prototype, key, { value, writable: true, configurable: true });
}
// Keyed by class, then by method name, which a computed member may make a Symbol.
// SetFunctionName: a symbol key names a method by its bracketed description.
function __methodKeyName(key) {
  if (typeof key !== 'symbol') return String(key);
  return key.description === undefined ? '' : `[${key.description}]`;
}
function __classMethodValue(cls, mname, evaluation) {
  const cache = evaluation ? __evaluationOf(evaluation) : null;
  const values = cache ? (cache.methods ||= new Map()) : __classMethodValues;
  let byName = values.get(cls);
  if (!byName) values.set(cls, (byName = new Map()));
  const info = classMethodTable[cls][mname];
  const funcIdx = info.funcIdx;
  let fn = byName.get(mname);
  if (!fn || fn.funcIdx !== funcIdx) {
    fn = function (...args) { return __classMemberCall(funcIdx, evaluation, this, args); };
    Object.defineProperty(fn, 'name', { value: __methodKeyName(mname) });
    Object.defineProperty(fn, 'length', { value: info.length });
    __defineHidden(fn, 'funcIdx', funcIdx);
    __defineHidden(fn, 'captures', [TAG_UNDEFINED]);
    __classMethodFns.add(fn);
    __withKindProto(fn, info.protoKind);
    byName.set(mname, fn);
  }
  return fn;
}

// `super[key]` read with `receiver` as `this`, from the prototype of the home object.
// The instance side of a class home walks the parent chain's accessors and methods,
// then the host base's prototype (or Object.prototype).
function __superGet(home, key, receiver) {
  const name = typeof key === 'string' ? key : __memDispatch.to_property_key(key);
  const own = (o, k) => o !== undefined && __hasOwn(o, k);
  if (home && home.__classHome__ !== undefined) {
    const cls = home.__classHome__;
    // The static side reads the parent's statics as a static member access does: fields,
    // named static methods and members of its class value.
    if (home.isStatic) {
      const ref = __classRefs.get(cls);
      const base = ref ? Object.getPrototypeOf(ref) : __classParentRef(classParentTable[cls]) || Function.prototype;
      return Reflect.get(base, name, receiver);
    }
    if (classParentTable[cls] === null) __throwNullReceiver(null, name);
    // `below` is the class whose parent is `last`; a function parent's prototype is its.
    let below = cls, last = null;
    for (let c = classParentTable[cls]; c; c = classParentTable[c]) {
      if (last !== null) below = last;
      last = c;
      const methods = classMethodTable[c];
      if (typeof name === 'string') {
        const accessor = classAccessorTable[c] && classAccessorTable[c][name];
        if (accessor) return accessor.get >= 0 ? __classMemberCall(accessor.get, undefined, receiver, []) : undefined;
        if (own(methods, name)) return __classMethodValue(c, name, __instanceEvaluationOf(receiver));
      }
      if (classParentTable[c] === null) return undefined;
    }
    if (__classFunctionParentProtos.has(below)) {
      const base = __classFunctionParentProtos.get(below);
      // A null one is the home's own prototype only when `cls` itself extends the function.
      if (base === null) return below === cls ? __throwNullReceiver(null, name) : undefined;
      return Reflect.get(base, name, receiver);
    }
    const host = last && !classMethodTable[last] ? globalThis[last] : undefined;
    const base = typeof host === 'function' ? host.prototype : Object.prototype;
    return Reflect.get(base, name, receiver);
  }
  // A home that is not an object is unbound, and reads undefined.
  if (!home || typeof home !== 'object') return undefined;
  const proto = Object.getPrototypeOf(home);
  if (proto === null) __throwNullReceiver(proto, name);
  return Reflect.get(proto, name, receiver);
}

// `null.x` / `undefined.x()` is a TypeError in JS. Thrown here, mem_call turns it into
// the pending exception under a WASM `try` and rethrows it outside one.
function __throwNullReceiver(obj, name) {
  // The host converts no object key here, and leaves it out of the message.
  const reading = __holdsProperties(name) ? '' : ` (reading '${String(name)}')`;
  throw new TypeError(`Cannot read properties of ${obj}${reading}`);
}

// A zero-argument native member in an async (JS) body: a method is called, a member
// the object has (a getter such as a Response's `status` or `headers`) is the read, and
// an absent member throws as calling it would.
function __jsNativeMember(obj, name) {
  const member = obj[name];
  if (typeof member === 'function') return __reflectApply(member, obj, []);
  if (name in Object(obj)) return member;
  throw new TypeError(String(name) + ' is not a function');
}

// A method call emitted in an async (JS) body, in two steps so that, as in `o.m(args)`,
// the method is looked up before the arguments are evaluated. A user-class instance (see
// __classInstance) keeps its methods in the WASM function table: a name its class
// chain defines wins over what the object inherits from Object.prototype (`toString`),
// and loses only to an own property. Otherwise the property is read exactly once (an
// inherited getter runs once), and a non-callable result throws in `__jsMethodInvoke`;
// only names in `__uiMethodMap`, on an instance or a primitive UI handle, keep the bridge
// route, which `__classDispatch` ends with.
function __jsMethodGet(obj, mname) {
  if (__holdsProperties(mname)) {
    if (obj === null || obj === undefined) __throwNullReceiver(obj, mname);
    mname = __memDispatch.to_property_key(mname);
  }
  const tagged = obj && typeof obj === 'object' && __classOf(obj)
    && !__hasOwn(obj, mname);
  if (tagged && __classHasMethod(__classOf(obj), mname)) {
    return { r: obj, m: mname, user: true };
  }
  const f = obj[mname];
  if ((tagged || typeof obj !== 'object') && typeof f !== 'function'
    && __hasOwn(__uiMethodMap, mname)) {
    return { r: obj, m: mname, user: true };
  }
  return { r: obj, m: mname, f };
}

// The host array methods, each with how many leading arguments it calls; the rest are data
// and keep their identity. Read at load, before the program can replace one.
const __arrayCallbackMethods = ['map', 'filter', 'forEach', 'find', 'findIndex', 'findLast',
  'findLastIndex', 'some', 'every', 'flatMap', 'reduce', 'reduceRight', 'sort', 'toSorted'];
const __arrayMethodCallbacks = new Map(Object.getOwnPropertyNames(Array.prototype)
  .filter((name) => name !== 'constructor' && typeof Array.prototype[name] === 'function')
  .map((name) => [Array.prototype[name], __arrayCallbackMethods.includes(name) ? 1 : 0]));

function __jsMethodInvoke(ref, args) {
  if (ref.user) {
    // As __invokeWasmCallback: a compiled method that threw under an enclosing WASM
    // `try` leaves the exception pending; rethrow it here so the async body rejects.
    const result = __classDispatch(ref.r, ref.m, args);
    __memDispatch.propagate_exception(true);
    return result;
  }
  if (__isPerryClosure(ref.f)) {
    const result = __callClosureMethod(ref.f, ref.r, args);
    __memDispatch.propagate_exception(true);
    return result;
  }
  if (typeof ref.f !== 'function') throw new TypeError(String(ref.m) + ' is not a function');
  // A compiled class method takes Perry values, as `reflect_apply` passes them.
  if (__classMethodFns.has(ref.f)) return __reflectApply(ref.f, ref.r, args);
  const callbacks = __arrayMethodCallbacks.get(ref.f) ?? args.length;
  return __reflectApply(ref.f, ref.r, __hostArgs(ref.f, args, ref.r, callbacks));
}

// Own keys only: `mname in methods` would also find Object.prototype's names.
function __classHasMethod(cls, mname) {
  for (let c = cls; c; c = classParentTable[c] || null) {
    const methods = classMethodTable[c];
    if (methods && __hasOwn(methods, mname)) return true;
  }
  return false;
}

function __classDispatch(objVal, mname, rawArgs) {
  // Only a null/undefined receiver throws: this function is also mem_call's fallback
  // for bridge names it does not know, where an absent method still yields undefined.
  if (objVal === null || objVal === undefined) __throwNullReceiver(objVal, mname);
  if (typeof objVal !== 'object' && typeof objVal !== 'function') {
    const fn = Reflect.get(Object.getPrototypeOf(objVal), mname, objVal);
    if (typeof fn === 'function') return __callHostFunction(fn, rawArgs, objVal);
  } else if (Array.isArray(objVal) && !__classOf(objVal)) {
    // Array methods whose JS-native impls need a plain-JS callback (not a Perry closure
    // handle) are routed through __memDispatch before reaching here — this fallback
    // catches methods the codegen doesn't special-case (at, findLast, flat, etc.). An
    // Array subclass instance reads its class's methods first.
    const fn = Array.prototype[mname];
    if (typeof fn === 'function') return __callHostFunction(fn, rawArgs, objVal);
  }
  // 1) Try class method table (for user-defined classes)
  // WASM functions use i64 (BigInt) params/returns
  if (objVal && typeof objVal === 'object' && __classOf(objVal)) {
    let cls = __classOf(objVal);
    while (cls) {
      const methods = classMethodTable[cls];
      // Own keys only (see __classHasMethod): `in` finds Object.prototype's `toString`
      // in a subclass's table and hands a host function to Table.get.
      if (methods && __hasOwn(methods, mname)) {
        const fn = wasmInstance?.exports.__indirect_function_table?.get(methods[mname].funcIdx);
        if (fn) {
          // Pad for omitted TS optional params (Issue #1035).
          const padded = __padBigintArgs(fn, 1, rawArgs.map(v => __jsValueToBits(v)));
          return __bitsToJsValue(fn(__jsValueToBits(objVal), ...padded));
        }
      }
      cls = classParentTable[cls] || null;
    }
  }
  if (objVal && (typeof objVal === 'object' || typeof objVal === 'function')) {
    try {
      const method = objVal[mname];
      if (typeof method === 'function') return __callHostFunction(method, rawArgs, objVal);
      if (__isPerryClosure(method)) return __callClosureMethod(method, objVal, rawArgs);
    } catch (error) {
      if (tryDepth === 0) throw error;
      currentException = error;
      return undefined;
    }
  }
  // 2) Try UI widget/state method dispatch
  const uiFnName = __uiMethodMap[mname];
  if (uiFnName) {
    const fn = __perryUiDispatch[uiFnName];
    if (fn) {
      return fn(objVal, ...rawArgs);
    }
  }
  return undefined;
}

// Convert raw u64 BigInt bits to a JS value, decoding NaN-boxed tags directly.
// Never reads NaN-boxed values as f64 (Firefox canonicalizes NaN through Float64Array).
// A void WASM function returns JS `undefined` rather than tagged bits.
function __bitsToJsValue(bits) {
  if (bits === undefined || bits === TAG_UNDEFINED) return undefined;
  if (bits === TAG_NULL) return null;
  if (bits === TAG_TRUE) return true;
  if (bits === TAG_FALSE) return false;
  const tag = bits >> 48n;
  if (tag === STRING_TAG) return stringTable[Number(bits & 0xFFFFFFFFn)];
  if (tag === POINTER_TAG) {
    const obj = handleStore.get(Number(bits & 0xFFFFFFFFn));
    return obj !== undefined ? obj : undefined;
  }
  if (tag === INT32_TAG) {
    // Sign-extend low 32 bits (Issue #133 item 6)
    return Number(BigInt.asIntN(32, bits & 0xFFFFFFFFn));
  }
  // Plain number — safe to read as f64 (not NaN-boxed)
  _u64[0] = bits;
  return _f64[0];
}

// Convert a JS value to raw u64 BigInt bits for writing to WASM memory.
// Never goes through f64 for NaN-boxed values (Firefox canonicalizes NaN).
function __jsValueToBits(v) {
  if (v === undefined) return TAG_UNDEFINED;
  if (v === null) return TAG_NULL;
  if (v === true) return TAG_TRUE;
  if (v === false) return TAG_FALSE;
  if (typeof v === 'number') { _f64[0] = v; return _u64[0]; }
  if (typeof v === 'string') {
    const id = stringTable.length;
    stringTable.push(v);
    return (STRING_TAG << 48n) | BigInt(id);
  }
  // Object/Array/Function → store as handle
  const id = allocHandle(v);
  return (POINTER_TAG << 48n) | BigInt(id);
}

// Boot the WASM module
// ffiImports: optional object mapping FFI function names to JS functions.
// These are injected into the "ffi" WASM import namespace for external native libraries.
async function bootPerryWasm(wasmBase64, ffiImports) {
  if (ffiImports) {
    if (typeof __ffiImports === 'undefined') {
      globalThis.__ffiImports = ffiImports;
    } else {
      Object.assign(__ffiImports, ffiImports);
    }
  }
  const wasmBytes = Uint8Array.from(atob(wasmBase64), c => c.charCodeAt(0));
  const imports = wrapImportsForI64(buildImports());
  const { instance } = await WebAssembly.instantiate(wasmBytes, imports);
  wasmInstance = instance;
  wasmMemory = instance.exports.memory;
  // Call the entry point
  if (instance.exports._start) {
    instance.exports._start();
  } else if (instance.exports.main) {
    instance.exports.main();
  }
}
