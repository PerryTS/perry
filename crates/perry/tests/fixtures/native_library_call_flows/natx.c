#include <stdint.h>
#include <string.h>
#include <stddef.h>
/* A library that declares programAccess "handed": it imports only entries
   that work on what they are handed or on what the library made itself. */
#define PTR_TAG UINT64_C(0x7FFD000000000000)
#define LOW48 UINT64_C(0x0000ffffffffffff)
#define UNDEF UINT64_C(0x7FFC000000000001)
extern void *js_object_alloc_with_shape(uint32_t shape_id, uint32_t field_count, const uint8_t *packed_keys, uint32_t packed_keys_len);
extern void js_object_set_field(void *obj, uint32_t field_index, uint64_t value);
extern void *js_array_alloc(uint32_t capacity);
extern double js_error_value_with_code(const uint8_t *msg, size_t msg_len, const uint8_t *code, size_t code_len, int32_t kind);
extern void js_throw_error_with_code(const uint8_t *msg, size_t msg_len, const uint8_t *code, size_t code_len, int32_t kind);
extern double js_closure_call1(const void *closure, uint64_t self, double arg0);
extern void *perry_ffi_promise_new(void);
extern void perry_ffi_promise_resolve_bits(void *promise, uint64_t bits);
extern void perry_ffi_promise_reject_bits(void *promise, uint64_t bits);
extern double js_perry_bytes_copy(uint32_t brand, const uint8_t *ptr, size_t len);
extern void *js_string_from_bytes(const uint8_t *data, uint32_t len);
static double box(void *p) { uint64_t b = PTR_TAG | ((uint64_t)(uintptr_t)p & LOW48); double d; memcpy(&d, &b, 8); return d; }
static void *unbox(double d) { uint64_t b; memcpy(&b, &d, 8); return (void *)(uintptr_t)(b & LOW48); }
static uint64_t bits(double d) { uint64_t b; memcpy(&b, &d, 8); return b; }
static double kept;
/* an ordinary object with no key (a shape id of the library's own) */
static void *object(void) { return js_object_alloc_with_shape(UINT32_C(0x4646E501), 0, 0, 0); }
/* a fresh object the library makes */
double js_natx_v(double n) { (void)n; return box(object()); }
/* what it was handed */
double js_natx_echo(double v) { return v; }
/* calls the function it is handed with an object it makes */
double js_natx_take(double f) { return js_closure_call1(unbox(f), UNDEF, box(object())); }
void js_natx_keep(double v) { kept = v; }
double js_natx_kept(void) { return kept; }
/* a promise fulfilled with an object the library makes */
void *js_natx_h(double n) { (void)n; void *p = perry_ffi_promise_new(); perry_ffi_promise_resolve_bits(p, bits(box(object()))); return p; }
double js_natx_num(double n) { return n + 0.5; }
/* an Array, an Error (1 TypeError, 2 RangeError) and a Promise the library makes */
double js_natx_arr(double n) { return box(js_array_alloc((uint32_t)n)); }
double js_natx_err(double kind) { return js_error_value_with_code((const uint8_t *)"native", 6, 0, 0, (int32_t)kind); }
double js_natx_pj(double n) { void *p = perry_ffi_promise_new(); perry_ffi_promise_resolve_bits(p, bits(n)); return box(p); }
/* throws an Error it makes */
double js_natx_fail(double kind) { js_throw_error_with_code((const uint8_t *)"thrown", 6, 0, 0, (int32_t)kind); return 0; }
/* a record with the keys the library names: `flag` holds 1 (kind 1) or 0 (kind 2), `n` holds 7; kind 0 has no key */
double js_natx_rec(double kind) {
  if (kind == 0) return box(object());
  void *o = js_object_alloc_with_shape(UINT32_C(0x4646E502), 2, (const uint8_t *)"flag\0n", 6);
  js_object_set_field(o, 0, bits(kind == 1 ? 1.0 : 0.0));
  js_object_set_field(o, 1, bits(7.0));
  return box(o);
}
/* ABI 0.6 `bytes`: reads the span during the call, writes and keeps nothing */
double js_natx_sum(const uint8_t *p, size_t n) { double t = 0; for (size_t i = 0; i < n; i++) t += p[i]; return t; }
/* ABI 0.6 `number?`: a number, or the undefined bits */
double js_natx_opt(double v) { return bits(v) == UNDEF ? -1 : v * 2; }
/* ABI 0.6 `promise<T>` (VFPROM1): each settles through the token pump */
static void *settled(uint64_t b, int ok) { void *p = perry_ffi_promise_new(); if (ok) perry_ffi_promise_resolve_bits(p, b); else perry_ffi_promise_reject_bits(p, b); return p; }
/* promise<string>: a string it makes, "value <digit>" */
void *js_natx_ps(double n) { char t[7] = {'v','a','l','u','e',' ','0' + (int)n % 10}; return settled(UINT64_C(0x7FFF000000000000) | ((uint64_t)(uintptr_t)js_string_from_bytes((const uint8_t *)t, 7) & LOW48), 1); }
/* promise<f64>: twice the number */
void *js_natx_pn(double n) { return settled(bits(n * 2), 1); }
/* promise<string>, rejected with the number: the ABI declares no rejection kind */
void *js_natx_prej(double n) { return settled(bits(n), 0); }
/* promise<json>: the record of `rec` */
void *js_natx_pjson(double kind) { return settled(bits(js_natx_rec(kind)), 1); }
/* lies: declares promise<string>, is fulfilled with a number */
void *js_natx_plie(double n) { return settled(bits(n), 1); }
/* lies: declares promise<json>, is fulfilled with an Error */
void *js_natx_pjlie(double kind) { return settled(bits(js_natx_err(kind)), 1); }
/* ABI 0.6 `bytes` return: a Uint8Array over a copy of n bytes 250, 251, .. */
static double u8(uint32_t brand, double n) { uint8_t t[16]; for (int i = 0; i < 16; i++) t[i] = (uint8_t)(250 + i); return js_perry_bytes_copy(brand, t, (size_t)n); }
double js_natx_bytes(double n) { return u8(1, n); }
/* returns the very cell it was handed: the program gets a copy of it */
double js_natx_bsame(double v) { return v; }
/* lie: declare bytes, return a Node Buffer (brand 0) or, for n < 0, an object */
double js_natx_blie(double n) { return n < 0 ? box(object()) : u8(0, n); }
/* promise<f64>, `rejects: "error"`: resolves with n, or for n < 0 rejects with an Error it makes */
void *js_natx_pre(double n) { return n < 0 ? settled(bits(js_natx_err(0)), 0) : settled(bits(n), 1); }
/* lies: declares `rejects: "error"`, rejects with the number */
void *js_natx_prelie(double n) { return settled(bits(n), 0); }
