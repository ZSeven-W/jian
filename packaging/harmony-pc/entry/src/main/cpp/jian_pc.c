// The N-API environment owns the list, so independent windows never share a
// renderer. All calls, including cleanup, are serialized on its ArkUI thread.
#include <errno.h>
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <napi/native_api.h>
#include <native_window/external_window.h>

typedef struct {
    uint32_t kind;
    float x, y, a, b;
    uint32_t mods;
    const uint8_t *text;
    size_t len;
} PcEvent;
extern void *jian_pc_open(void *, uint32_t, uint32_t, float);
extern int32_t jian_pc_event(void *, const PcEvent *);
extern void jian_pc_close(void *);

typedef struct Surface {
    uint64_t id;
    OHNativeWindow *window;
    void *host;
    struct Surface *next;
} Surface;

static void release(Surface *s) {
    if (s->host) jian_pc_close(s->host);
    if (s->window) OH_NativeWindow_DestroyNativeWindow(s->window);
    free(s);
}

static void cleanup(void *owner) {
    Surface **head = owner;
    while (*head) {
        Surface *s = *head;
        *head = s->next;
        release(s);
    }
    free(head);
}

static int32_t send(napi_env env, napi_callback_info info) {
    napi_value argv[8];
    size_t argc = 8;
    void *owner = NULL;
    if (napi_get_cb_info(env, info, &argc, argv, NULL, &owner) != napi_ok || argc != 8 || !owner) return -1;
    char key[32];
    size_t size;
    if (napi_get_value_string_utf8(env, argv[0], NULL, 0, &size) != napi_ok || size == 0 || size > 20 ||
        napi_get_value_string_utf8(env, argv[0], key, sizeof key, &size) != napi_ok) return -1;
    for (size_t i=0;i<size;i++) if (key[i]<'0' || key[i]>'9') return -1;
    errno = 0;
    uint64_t id = strtoull(key, NULL, 10);
    if (errno || !id) return -1;
    PcEvent ev = {0};
    if (napi_get_value_uint32(env, argv[1], &ev.kind) != napi_ok ||
        napi_get_value_uint32(env, argv[6], &ev.mods) != napi_ok) return -1;
    float *coords[] = {&ev.x,&ev.y,&ev.a,&ev.b};
    for (size_t i=0;i<4;i++) {
        double value;
        if (napi_get_value_double(env, argv[i+2], &value) != napi_ok || !isfinite(value) || fabs(value)>1e7) return -1;
        *coords[i]=(float)value;
    }

    Surface **link = owner;
    while (*link && (*link)->id != id) link = &(*link)->next;
    if (ev.kind == 19) {
        if (*link) {
            Surface *s=*link;
            *link=s->next;
            release(s);
        }
        return 0;
    }
    if (ev.kind == 0 && !*link) {
        if (ev.x<1 || ev.y<1 || ev.a<=0) return -1;
        Surface *s=calloc(1,sizeof *s);
        if (!s) return -6;
        s->id=id;
        if (OH_NativeWindow_CreateNativeWindowFromSurfaceId(id,&s->window)!=0 || !s->window) {
            release(s);
            return -7;
        }
        s->host=jian_pc_open(s->window,(uint32_t)ev.x,(uint32_t)ev.y,ev.a);
        if (!s->host) {
            release(s);
            return -8;
        }
        *link=s;
        return 0;
    }
    if (!*link) return -9;
    if (ev.kind==0) ev.kind=1;
    if (ev.kind==1 && (ev.x<0 || ev.y<0)) return -1;
    if (napi_get_value_string_utf8(env, argv[7], NULL, 0, &ev.len)!=napi_ok || ev.len>16u*1024*1024) return -2;
    char *text = NULL;
    if (ev.len) {
        text=malloc(ev.len+1);
        if (!text) return -6;
        if (napi_get_value_string_utf8(env, argv[7], text, ev.len+1,&ev.len)!=napi_ok) {
            free(text);
            return -2;
        }
        ev.text=(const uint8_t*)text;
    }
    int32_t result=jian_pc_event((*link)->host,&ev);
    free(text);
    return result;
}

static napi_value dispatch(napi_env env,napi_callback_info info) {
    napi_value result;
    if (napi_create_int32(env,send(env,info),&result)!=napi_ok) return NULL;
    return result;
}

static napi_value init(napi_env env,napi_value exports){
    Surface **owner=calloc(1,sizeof *owner);
    if (!owner) return NULL;
    if (napi_add_env_cleanup_hook(env,cleanup,owner)!=napi_ok) { free(owner); return NULL; }
    napi_property_descriptor prop={"dispatch",NULL,dispatch,NULL,NULL,NULL,napi_default,owner};
    if(napi_define_properties(env,exports,1,&prop)!=napi_ok) return NULL;
    return exports;
}

static napi_module module={.nm_version=1,.nm_register_func=init,.nm_modname="jian_pc"};
__attribute__((constructor)) static void register_module(void){napi_module_register(&module);}
