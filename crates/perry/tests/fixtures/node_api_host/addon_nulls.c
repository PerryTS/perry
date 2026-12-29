/* Calls that pass the null arguments Node accepts. */
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define NAPI_IMPORT __attribute__((visibility("default")))
#define NAPI_EXPORT __attribute__((visibility("default")))

typedef void* napi_env;
typedef void* napi_value;
typedef void* napi_callback_info;
typedef void* napi_async_context;
typedef void* napi_async_work;
typedef int32_t napi_status;
typedef napi_value (*napi_callback)(napi_env, napi_callback_info);
typedef void (*napi_finalize)(napi_env, void*, void*);
typedef void (*napi_async_execute_callback)(napi_env, void*);
typedef void (*napi_async_complete_callback)(napi_env, napi_status, void*);

NAPI_IMPORT napi_status napi_create_function(
    napi_env, const char*, size_t, napi_callback, void*, napi_value*);
NAPI_IMPORT napi_status napi_get_cb_info(
    napi_env, napi_callback_info, size_t*, napi_value*, napi_value*, void**);
NAPI_IMPORT napi_status napi_get_boolean(napi_env, bool, napi_value*);
NAPI_IMPORT napi_status napi_create_string_utf8(napi_env, const char*, size_t, napi_value*);
NAPI_IMPORT napi_status napi_set_named_property(napi_env, napi_value, const char*, napi_value);
NAPI_IMPORT napi_status napi_wrap(napi_env, napi_value, void*, napi_finalize, void*, void**);
NAPI_IMPORT napi_status napi_remove_wrap(napi_env, napi_value, void**);
NAPI_IMPORT napi_status napi_make_callback(
    napi_env, napi_async_context, napi_value, napi_value, size_t, const napi_value*, napi_value*);
NAPI_IMPORT napi_status napi_create_async_work(
    napi_env, napi_value, napi_value, napi_async_execute_callback, napi_async_complete_callback,
    void*, napi_async_work*);
NAPI_IMPORT napi_status napi_queue_async_work(napi_env, napi_async_work);

static int wrapped = 7;

static napi_value remove_wrap(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value object = 0;
  napi_value result = 0;
  bool done = napi_get_cb_info(env, info, &argc, &object, 0, 0) == 0 &&
              napi_wrap(env, object, &wrapped, 0, 0, 0) == 0 &&
              napi_remove_wrap(env, object, 0) == 0 &&
              napi_remove_wrap(env, object, 0) != 0;
  napi_get_boolean(env, done, &result);
  return result;
}

static napi_value call_without_context(napi_env env, napi_callback_info info) {
  size_t argc = 2;
  napi_value argv[2] = {0, 0};
  napi_value result = 0;
  napi_get_cb_info(env, info, &argc, argv, 0, 0);
  if (napi_make_callback(env, 0, argv[0], argv[1], 0, 0, &result) != 0) return 0;
  return result;
}

static napi_value empty_string(napi_env env, napi_callback_info info) {
  napi_value result = 0;
  (void)info;
  if (napi_create_string_utf8(env, 0, 0, &result) != 0) return 0;
  return result;
}

static void execute(napi_env env, void* data) {
  (void)env;
  (void)data;
}

static napi_value work_without_complete(napi_env env, napi_callback_info info) {
  napi_value name = 0;
  napi_value result = 0;
  napi_async_work work = 0;
  (void)info;
  bool queued = napi_create_string_utf8(env, "work", 4, &name) == 0 &&
                napi_create_async_work(env, 0, name, execute, 0, 0, &work) == 0 &&
                napi_queue_async_work(env, work) == 0;
  napi_get_boolean(env, queued, &result);
  return result;
}

NAPI_EXPORT int32_t node_api_module_get_api_version_v1(void) { return 8; }

NAPI_EXPORT napi_value napi_register_module_v1(napi_env env, napi_value exports) {
  static const struct { const char* name; napi_callback callback; } functions[] = {
      {"removeWrap", remove_wrap},
      {"callWithoutContext", call_without_context},
      {"emptyString", empty_string},
      {"workWithoutComplete", work_without_complete},
  };
  for (size_t index = 0; index < sizeof functions / sizeof functions[0]; index++) {
    napi_value function = 0;
    if (napi_create_function(env, functions[index].name, (size_t)-1, functions[index].callback, 0,
                             &function) != 0 ||
        napi_set_named_property(env, exports, functions[index].name, function) != 0) {
      return 0;
    }
  }
  return exports;
}
