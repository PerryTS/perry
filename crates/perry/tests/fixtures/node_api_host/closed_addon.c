#include <stddef.h>
#include <stdint.h>

#if defined(_WIN32)
#define IMPORT __declspec(dllimport)
#define EXPORT __declspec(dllexport)
#else
#define IMPORT
#define EXPORT __attribute__((visibility("default")))
#endif

typedef void* napi_env;
typedef void* napi_value;
typedef void* napi_callback_info;
typedef int32_t napi_status;
typedef napi_value (*napi_callback)(napi_env, napi_callback_info);
typedef struct {
  const char* utf8name;
  napi_value name;
  napi_callback method, getter, setter;
  napi_value value;
  int32_t attributes;
  void* data;
} napi_property_descriptor;

IMPORT napi_status napi_create_function(
    napi_env, const char*, size_t, napi_callback, void*, napi_value*);
IMPORT napi_status napi_get_cb_info(
    napi_env, napi_callback_info, size_t*, napi_value*, napi_value*, void**);
IMPORT napi_status napi_set_named_property(napi_env, napi_value, const char*, napi_value);
IMPORT napi_status napi_create_string_utf8(napi_env, const char*, size_t, napi_value*);
IMPORT napi_status napi_create_arraybuffer(napi_env, size_t, void**, napi_value*);
IMPORT napi_status napi_create_typedarray(
    napi_env, int32_t, size_t, napi_value, size_t, napi_value*);
IMPORT napi_status napi_define_properties(
    napi_env, napi_value, size_t, const napi_property_descriptor*);

static napi_value argument(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value value = 0;
  napi_get_cb_info(env, info, &argc, &value, 0, 0);
  return value;
}

static napi_value echo(napi_env env, napi_callback_info info) { return argument(env, info); }

/* A BigInt64Array of one element, -4. */
static napi_value wide(napi_env env, napi_callback_info info) {
  void* data = 0;
  napi_value buffer = 0;
  napi_value view = 0;
  napi_create_arraybuffer(env, 8, &data, &buffer);
  *(int64_t*)data = -4;
  napi_create_typedarray(env, 9, 1, buffer, 0, &view);
  return view;
}

/* Gives the RegExp it is handed the flags "iu". */
static napi_value unicode(napi_env env, napi_callback_info info) {
  napi_value regexp = argument(env, info);
  napi_property_descriptor flags = {"flags"};
  napi_create_string_utf8(env, "iu", 2, &flags.value);
  napi_define_properties(env, regexp, 1, &flags);
  return regexp;
}

EXPORT napi_value napi_register_module_v1(napi_env env, napi_value exports) {
  static const struct { const char* name; napi_callback run; } functions[] = {
      {"echo", echo}, {"wide", wide}, {"unicode", unicode}};
  for (size_t at = 0; at < 3; at++) {
    napi_value function = 0;
    napi_create_function(env, functions[at].name, (size_t)-1, functions[at].run, 0, &function);
    napi_set_named_property(env, exports, functions[at].name, function);
  }
  return exports;
}
