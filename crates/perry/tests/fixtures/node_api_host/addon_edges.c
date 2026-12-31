/* What an addon sees and causes at the edges of JavaScript values. */
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#if defined(_WIN32)
#define NAPI_EXPORT __declspec(dllexport)
#else
#define NAPI_EXPORT __attribute__((visibility("default")))
#endif

typedef void* napi_env;
typedef void* napi_value;
typedef void* napi_callback_info;
typedef void* napi_deferred;
typedef int32_t napi_status;
typedef napi_value (*napi_callback)(napi_env, napi_callback_info);
typedef struct {
  const char* error_message;
  void* engine_reserved;
  uint32_t engine_error_code;
  napi_status error_code;
} napi_extended_error_info;
typedef struct {
  const char* utf8name;
  napi_value name;
  napi_callback method;
  napi_callback getter;
  napi_callback setter;
  napi_value value;
  int32_t attributes;
  void* data;
} napi_property_descriptor;

napi_status napi_get_last_error_info(napi_env, const napi_extended_error_info**);
napi_status napi_is_exception_pending(napi_env, bool*);
napi_status napi_throw_error(napi_env, const char*, const char*);
napi_status napi_throw(napi_env, napi_value);
napi_status napi_throw_type_error(napi_env, const char*, const char*);
napi_status napi_is_error(napi_env, napi_value, bool*);
napi_status napi_create_error(napi_env, napi_value, napi_value, napi_value*);
napi_status napi_create_function(napi_env, const char*, size_t, napi_callback, void*, napi_value*);
napi_status napi_get_cb_info(
    napi_env, napi_callback_info, size_t*, napi_value*, napi_value*, void**);
napi_status napi_get_boolean(napi_env, bool, napi_value*);
napi_status napi_typeof(napi_env, napi_value, int32_t*);
napi_status napi_create_int32(napi_env, int32_t, napi_value*);
napi_status napi_create_string_utf8(napi_env, const char*, size_t, napi_value*);
napi_status napi_coerce_to_string(napi_env, napi_value, napi_value*);
napi_status napi_instanceof(napi_env, napi_value, napi_value, bool*);
napi_status napi_get_named_property(napi_env, napi_value, const char*, napi_value*);
napi_status napi_set_named_property(napi_env, napi_value, const char*, napi_value);
napi_status napi_call_function(
    napi_env, napi_value, napi_value, size_t, const napi_value*, napi_value*);
napi_status napi_create_promise(napi_env, napi_deferred*, napi_value*);
napi_status napi_resolve_deferred(napi_env, napi_deferred, napi_value);
napi_status napi_reject_deferred(napi_env, napi_deferred, napi_value);
napi_status napi_wrap(napi_env, napi_value, void*, void*, void*, void**);
napi_status napi_unwrap(napi_env, napi_value, void**);
napi_status napi_define_class(napi_env, const char*, size_t, napi_callback, void*, size_t,
    const napi_property_descriptor*, napi_value*);

#define ARGS(count)                                     \
  size_t argc = count;                                  \
  napi_value argv[count] = {0};                         \
  napi_value self = 0;                                  \
  napi_value result = 0;                                \
  napi_get_cb_info(env, info, &argc, argv, &self, 0);   \
  (void)self

/* As node-addon-api does it: the pending exception, or the text of the last error. */
static napi_value fail(napi_env env) {
  const napi_extended_error_info* last = 0;
  bool pending = false;
  napi_get_last_error_info(env, &last);
  const char* message = last->error_message;
  napi_is_exception_pending(env, &pending);
  if (!pending) napi_throw_error(env, 0, message);
  return 0;
}

static napi_value echo(napi_env env, napi_callback_info info) {
  ARGS(1);
  (void)result;
  return argv[0];
}

static napi_value kind(napi_env env, napi_callback_info info) {
  ARGS(1);
  int32_t type = 0;
  if (napi_typeof(env, argv[0], &type) != 0) return fail(env);
  napi_create_int32(env, type, &result);
  return result;
}

static napi_value receiver(napi_env env, napi_callback_info info) {
  ARGS(1);
  (void)result;
  return self;
}

static napi_value tostr(napi_env env, napi_callback_info info) {
  ARGS(1);
  if (napi_coerce_to_string(env, argv[0], &result) != 0) return fail(env);
  return result;
}

static napi_value isa(napi_env env, napi_callback_info info) {
  ARGS(2);
  bool is = false;
  if (napi_instanceof(env, argv[0], argv[1], &is) != 0) return fail(env);
  napi_get_boolean(env, is, &result);
  return result;
}

static napi_value put(napi_env env, napi_callback_info info) {
  ARGS(2);
  if (napi_set_named_property(env, argv[0], "q", argv[1]) != 0) return fail(env);
  return argv[0];
}

static napi_value get(napi_env env, napi_callback_info info) {
  ARGS(1);
  if (napi_get_named_property(env, argv[0], "q", &result) != 0) return fail(env);
  return result;
}

static napi_value call(napi_env env, napi_callback_info info) {
  ARGS(2);
  if (napi_call_function(env, argv[1], argv[0], 0, 0, &result) != 0) return fail(env);
  return result;
}

static napi_value thr(napi_env env, napi_callback_info info) {
  ARGS(1);
  napi_throw(env, argv[0]);
  return result;
}

static napi_value thrt(napi_env env, napi_callback_info info) {
  (void)info;
  napi_throw_type_error(env, "E_CODE", "typed");
  return 0;
}

static napi_value iserr(napi_env env, napi_callback_info info) {
  ARGS(1);
  bool is = false;
  napi_is_error(env, argv[0], &is);
  napi_get_boolean(env, is, &result);
  return result;
}

static napi_value mkerr(napi_env env, napi_callback_info info) {
  (void)info;
  napi_value code, message, result = 0;
  napi_create_string_utf8(env, "E_MADE", 6, &code);
  napi_create_string_utf8(env, "made", 4, &message);
  napi_create_error(env, code, message, &result);
  return result;
}

static napi_value resolved(napi_env env, napi_callback_info info) {
  ARGS(1);
  napi_deferred deferred;
  if (napi_create_promise(env, &deferred, &result) != 0) return fail(env);
  if (napi_resolve_deferred(env, deferred, argv[0]) != 0) return fail(env);
  return result;
}

static napi_value rejected(napi_env env, napi_callback_info info) {
  ARGS(1);
  napi_deferred deferred;
  if (napi_create_promise(env, &deferred, &result) != 0) return fail(env);
  if (napi_reject_deferred(env, deferred, argv[0]) != 0) return fail(env);
  return result;
}

static int32_t count = 41;

static napi_value counter(napi_env env, napi_callback_info info) {
  ARGS(1);
  (void)result;
  if (napi_wrap(env, self, &count, 0, 0, 0) != 0) return fail(env);
  return self;
}

static napi_value counted(napi_env env, napi_callback_info info) {
  ARGS(1);
  void* data = 0;
  if (napi_unwrap(env, self, &data) != 0) return fail(env);
  napi_create_int32(env, *(int32_t*)data, &result);
  return result;
}

static napi_value unwrap(napi_env env, napi_callback_info info) {
  ARGS(1);
  void* data = 0;
  if (napi_unwrap(env, argv[0], &data) != 0) return fail(env);
  napi_create_int32(env, *(int32_t*)data, &result);
  return result;
}

NAPI_EXPORT napi_value napi_register_module_v1(napi_env env, napi_value exports) {
  static const struct {
    const char* name;
    napi_callback callback;
  } functions[] = {
      {"echo", echo},   {"kind", kind},         {"receiver", receiver}, {"tostr", tostr},
      {"isa", isa},     {"put", put},           {"get", get},           {"call", call},
      {"thr", thr},     {"thrt", thrt},         {"iserr", iserr},       {"mkerr", mkerr},
      {"unwrap", unwrap}, {"resolved", resolved}, {"rejected", rejected},
  };
  for (size_t i = 0; i < sizeof(functions) / sizeof(functions[0]); i++) {
    napi_value function;
    napi_create_function(env, functions[i].name, (size_t)-1, functions[i].callback, 0, &function);
    napi_set_named_property(env, exports, functions[i].name, function);
  }
  const napi_property_descriptor members[] = {
      {"read", 0, counted, 0, 0, 0, 0, 0},
      {"value", 0, 0, counted, 0, 0, 0, 0},
      {"make", 0, receiver, 0, 0, 0, 1 << 10, 0},
  };
  napi_value class;
  napi_define_class(env, "Counter", (size_t)-1, counter, 0, 3, members, &class);
  napi_set_named_property(env, exports, "Counter", class);
  return exports;
}
