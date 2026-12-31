#include <stddef.h>
#include <stdint.h>

#define IMPORT __declspec(dllimport)

typedef void* napi_env;
typedef void* napi_value;
typedef void* napi_callback_info;
typedef int32_t napi_status;
typedef napi_value (*napi_callback)(napi_env, napi_callback_info);

IMPORT void* __stdcall GetModuleHandleA(const char*);
IMPORT void* __stdcall GetProcAddress(void*, const char*);
IMPORT napi_status napi_create_function(
    napi_env, const char*, size_t, napi_callback, void*, napi_value*);
IMPORT napi_status napi_get_cb_info(
    napi_env, napi_callback_info, size_t*, napi_value*, napi_value*, void**);
IMPORT napi_status napi_get_value_int32(napi_env, napi_value, int32_t*);
IMPORT napi_status napi_set_named_property(
    napi_env, napi_value, const char*, napi_value);

/* `lookup(0)` asks for a name of this file, `lookup(1)` for one built here:
   each letter of the text is one too high. */
static napi_value lookup(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value argument = 0;
  napi_value result = 0;
  int32_t build = 0;
  void* host = GetModuleHandleA(0);
  napi_get_cb_info(env, info, &argc, &argument, 0, 0);
  napi_get_value_int32(env, argument, &build);
  if (!build) {
    napi_status (*create)(napi_env, double, napi_value*) =
        (napi_status(*)(napi_env, double, napi_value*))GetProcAddress(host, "napi_create_double");
    create(env, 4.5, &result);
  } else {
    char name[] = "obqj`dsfbuf`tzncpm";
    for (char* at = name; *at; at++) *at -= 1;
    napi_status (*create)(napi_env, napi_value, napi_value*) =
        (napi_status(*)(napi_env, napi_value, napi_value*))GetProcAddress(host, name);
    create(env, 0, &result);
  }
  return result;
}

__declspec(dllexport) napi_value napi_register_module_v1(napi_env env, napi_value exports) {
  napi_value function = 0;
  napi_create_function(env, "lookup", 6, lookup, 0, &function);
  napi_set_named_property(env, exports, "lookup", function);
  return exports;
}
