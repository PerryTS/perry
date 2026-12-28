#include <stdint.h>
#include <string.h>
#define PTR_TAG UINT64_C(0x7FFD000000000000)
#define LOW48 UINT64_C(0x0000ffffffffffff)
#define UNDEF UINT64_C(0x7FFC000000000001)
extern void *js_uint8array_alloc(int32_t length);
extern double js_closure_call1(const void *closure, uint64_t self, double arg0);
extern void js_buffer_set(void *buf, int32_t index, int32_t value);
extern void js_object_set_field_by_name(void *obj, const void *key, double value);
static double box(void *p) { uint64_t b = PTR_TAG | ((uint64_t)(uintptr_t)p & LOW48); double d; memcpy(&d, &b, 8); return d; }
static void *unbox(double d) { uint64_t b; memcpy(&b, &d, 8); return (void *)(uintptr_t)(b & LOW48); }
static double later_fn;
/* jsvalue result: a fresh Uint8Array of n zero bytes */
double js_natfix_bytes(double n) { return box(js_uint8array_alloc((int32_t)n)); }
/* jsvalue result: its argument */
double js_natfix_echo(double v) { return v; }
/* jsvalue result: its second argument; an integer-register lowering reads the first */
double js_natfix_second(double a, double b) { (void)a; return b; }
/* calls f(v) now, returns what f returns */
double js_natfix_call(double f, double v) { return js_closure_call1(unbox(f), UNDEF, v); }
/* the top 17 bits of what f returns, the word as a foreign decoder sees it */
double js_natfix_word(double f) { double d = js_closure_call1(unbox(f), UNDEF, 0); uint64_t b; memcpy(&b, &d, 8); return (double)(b >> 47); }
/* keeps f; js_natfix_fire (all-primitive) calls it later */
void js_natfix_later(double f) { later_fn = f; }
double js_natfix_fire(double v) { return js_closure_call1(unbox(later_fn), UNDEF, v); }
/* writes byte i of the Uint8Array it is handed */
void js_natfix_poke(double ta, double i, double v) { js_buffer_set(unbox(ta), (int32_t)i, (int32_t)v); }
/* stores obj[key] = v */
void js_natfix_set(double obj, double key, double v) { js_object_set_field_by_name(unbox(obj), unbox(key), v); }
/* a number: 2^32 */
double js_natfix_num(void) { return 4294967296.0; }
/* all-primitive signature, yet it calls the function js_natfix_later kept */
double js_natfix_firen(double v) { return js_closure_call1(unbox(later_fn), UNDEF, v); }

extern void *js_promise_resolved(double value);
int64_t js_natfix_read_json(void *s) { return (int64_t)(uintptr_t)s; }
void *js_natfix_done(double d) { return js_promise_resolved(d); }
