#include <stdbool.h>
#include <stddef.h>

/* An addon that writes what it is handed: a property, a definition, a delete,
 * through a call argument, `this`, a kept reference and a callback. */
typedef struct napi_env__* napi_env;
typedef struct napi_value__* napi_value;
typedef struct napi_ref__* napi_ref;
typedef struct napi_callback_info__* napi_callback_info;
typedef int napi_status;
typedef napi_value (*napi_callback)(napi_env, napi_callback_info);
typedef struct {
    const char* utf8name;
    napi_value name;
    napi_callback method, getter, setter;
    napi_value value;
    int attributes;
    void* data;
} napi_property_descriptor;

extern napi_status napi_get_cb_info(napi_env, napi_callback_info, size_t*, napi_value*, napi_value*, void**);
extern napi_status napi_set_property(napi_env, napi_value, napi_value, napi_value);
extern napi_status napi_delete_property(napi_env, napi_value, napi_value, bool*);
extern napi_status napi_define_properties(napi_env, napi_value, size_t, const napi_property_descriptor*);
extern napi_status napi_create_reference(napi_env, napi_value, unsigned, napi_ref*);
extern napi_status napi_get_reference_value(napi_env, napi_ref, napi_value*);
extern napi_status napi_call_function(napi_env, napi_value, napi_value, size_t, const napi_value*, napi_value*);
extern napi_status napi_get_undefined(napi_env, napi_value*);
extern napi_status napi_create_function(napi_env, const char*, size_t, napi_callback, void*, napi_value*);
extern napi_status napi_set_named_property(napi_env, napi_value, const char*, napi_value);

static napi_ref kept;

static napi_value undefined(napi_env env) {
    napi_value result = NULL;
    napi_get_undefined(env, &result);
    return result;
}

/* set(object, key, value) */
static napi_value set(napi_env env, napi_callback_info info) {
    size_t argc = 3;
    napi_value argv[3];
    napi_get_cb_info(env, info, &argc, argv, NULL, NULL);
    napi_set_property(env, argv[0], argv[1], argv[2]);
    return undefined(env);
}

/* define(object, key, value): writable, enumerable, configurable */
static napi_value define(napi_env env, napi_callback_info info) {
    size_t argc = 3;
    napi_value argv[3];
    napi_get_cb_info(env, info, &argc, argv, NULL, NULL);
    napi_property_descriptor property = {0};
    property.name = argv[1];
    property.value = argv[2];
    property.attributes = 7;
    napi_define_properties(env, argv[0], 1, &property);
    return undefined(env);
}

/* remove(object, key) */
static napi_value remove_key(napi_env env, napi_callback_info info) {
    size_t argc = 2;
    napi_value argv[2];
    bool deleted = false;
    napi_get_cb_info(env, info, &argc, argv, NULL, NULL);
    napi_delete_property(env, argv[0], argv[1], &deleted);
    return undefined(env);
}

/* keep(object): writes nothing yet */
static napi_value keep(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value argv[1];
    napi_get_cb_info(env, info, &argc, argv, NULL, NULL);
    napi_create_reference(env, argv[0], 1, &kept);
    return undefined(env);
}

/* setKept(key, value): writes the object of the earlier keep() */
static napi_value set_kept(napi_env env, napi_callback_info info) {
    size_t argc = 2;
    napi_value argv[2], object;
    napi_get_cb_info(env, info, &argc, argv, NULL, NULL);
    napi_get_reference_value(env, kept, &object);
    napi_set_property(env, object, argv[0], argv[1]);
    return undefined(env);
}

/* setThis(key, value): writes its receiver */
static napi_value set_this(napi_env env, napi_callback_info info) {
    size_t argc = 2;
    napi_value argv[2], receiver;
    napi_get_cb_info(env, info, &argc, argv, &receiver, NULL);
    napi_set_property(env, receiver, argv[0], argv[1]);
    return undefined(env);
}

/* setIn(object, name, key, value): object[name][key] = value */
extern napi_status napi_get_property(napi_env, napi_value, napi_value, napi_value*);
static napi_value set_in(napi_env env, napi_callback_info info) {
    size_t argc = 4;
    napi_value argv[4], inner;
    napi_get_cb_info(env, info, &argc, argv, NULL, NULL);
    napi_get_property(env, argv[0], argv[1], &inner);
    napi_set_property(env, inner, argv[2], argv[3]);
    return undefined(env);
}

/* callKept(callback): callback(the object of the earlier keep()) */
static napi_value call_kept(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value argv[1], object, result = NULL;
    napi_get_cb_info(env, info, &argc, argv, NULL, NULL);
    napi_get_reference_value(env, kept, &object);
    napi_call_function(env, undefined(env), argv[0], 1, &object, &result);
    return result;
}

/* setReturned(callback, key, value): callback()[key] = value */
static napi_value set_returned(napi_env env, napi_callback_info info) {
    size_t argc = 3;
    napi_value argv[3], object = NULL;
    napi_get_cb_info(env, info, &argc, argv, NULL, NULL);
    napi_call_function(env, undefined(env), argv[0], 0, NULL, &object);
    napi_set_property(env, object, argv[1], argv[2]);
    return undefined(env);
}

static void export_function(napi_env env, napi_value exports, const char* name, napi_callback callback) {
    napi_value function;
    napi_create_function(env, name, (size_t)-1, callback, NULL, &function);
    napi_set_named_property(env, exports, name, function);
}

__attribute__((visibility("default"))) napi_value napi_register_module_v1(napi_env env, napi_value exports) {
    export_function(env, exports, "set", set);
    export_function(env, exports, "define", define);
    export_function(env, exports, "remove", remove_key);
    export_function(env, exports, "keep", keep);
    export_function(env, exports, "setKept", set_kept);
    export_function(env, exports, "setThis", set_this);
    export_function(env, exports, "setIn", set_in);
    export_function(env, exports, "callKept", call_kept);
    export_function(env, exports, "setReturned", set_returned);
    return exports;
}
