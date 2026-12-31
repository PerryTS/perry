#include <stdatomic.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <unistd.h>

typedef struct napi_env__ *napi_env;
typedef struct napi_value__ *napi_value;
typedef struct napi_callback_info__ *napi_callback_info;
typedef struct napi_async_work__ *napi_async_work;
typedef int napi_status;
typedef napi_value (*napi_callback)(napi_env env, napi_callback_info info);

extern napi_status napi_create_function(napi_env env, const char *name, size_t length,
                                        napi_callback callback, void *data, napi_value *result);
extern napi_status napi_create_string_utf8(napi_env env, const char *text, size_t length,
                                           napi_value *result);
extern napi_status napi_create_int32(napi_env env, int32_t value, napi_value *result);
extern napi_status napi_set_named_property(napi_env env, napi_value object, const char *name,
                                           napi_value value);
extern napi_status napi_create_async_work(napi_env env, napi_value resource, napi_value name,
                                          void (*execute)(napi_env, void *),
                                          void (*complete)(napi_env, napi_status, void *),
                                          void *data, napi_async_work *result);
extern napi_status napi_queue_async_work(napi_env env, napi_async_work work);
extern napi_status napi_delete_async_work(napi_env env, napi_async_work work);

static atomic_int started;

// Half a second of work.
static void execute(napi_env env, void *data) {
  (void)env;
  (void)data;
  atomic_fetch_add(&started, 1);
  for (int i = 0; i < 100; i++) usleep(5000);
}

static void complete(napi_env env, napi_status status, void *data) {
  (void)status;
  napi_delete_async_work(env, *(napi_async_work *)data);
  free(data);
}

// Queues one work item and returns once its `execute` runs.
static napi_value begin(napi_env env, napi_callback_info info) {
  (void)info;
  int before = atomic_load(&started);
  napi_async_work *work = malloc(sizeof *work);
  napi_value name, result;
  napi_create_string_utf8(env, "sleep", 5, &name);
  napi_create_async_work(env, NULL, name, execute, complete, work, work);
  napi_queue_async_work(env, *work);
  while (atomic_load(&started) == before) usleep(1000);
  napi_create_int32(env, 1, &result);
  return result;
}

__attribute__((visibility("default"))) napi_value napi_register_module_v1(napi_env env,
                                                                           napi_value exports) {
  napi_value function;
  napi_create_function(env, "begin", 5, begin, NULL, &function);
  napi_set_named_property(env, exports, "begin", function);
  return exports;
}
