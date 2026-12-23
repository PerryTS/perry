#include <stdint.h>
#include <string.h>
extern double js_object_get_field_by_name(const void *obj, const void *key);
double natind_helper(double o) {
  uint64_t b;
  memcpy(&b, &o, 8);
  return js_object_get_field_by_name((const void *)(uintptr_t)(b & UINT64_C(0x0000ffffffffffff)), 0);
}
