#include <stdint.h>
#include <stddef.h>

typedef struct napi_env__ *napi_env;
typedef struct napi_value__ *napi_value;
typedef int napi_status;

typedef napi_value (*addon_init)(napi_env env, napi_value exports);
typedef struct {
  int nm_version;
  unsigned int nm_flags;
  const char *nm_filename;
  addon_init nm_register_func;
  const char *nm_modname;
  void *nm_priv;
  void *reserved[4];
} napi_module;

extern void napi_module_register(napi_module *module);
extern napi_status napi_create_int32(napi_env env, int32_t value, napi_value *result);
extern napi_status napi_set_named_property(napi_env env, napi_value object, const char *name,
                                           napi_value value);

static napi_value init(napi_env env, napi_value exports) {
  napi_value answer;
  napi_create_int32(env, 42, &answer);
  napi_set_named_property(env, exports, "answer", answer);
  return exports;
}

static napi_module module = {1, 0, "addon_self_registered.c", init, "self_registered", NULL, {0}};

__attribute__((constructor)) static void register_module(void) { napi_module_register(&module); }
