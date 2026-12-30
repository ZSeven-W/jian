#include <stdbool.h>
#include <stdint.h>
#include <stddef.h>
// The N-API environment owns the list, so independent windows never share a
// renderer. All calls, including cleanup, are serialized on its ArkUI thread.
#include <native_drawing/drawing_pixel_map.h>
#include <arkui/native_interface.h>
#include <arkui/native_node.h>
#include <arkui/native_node_napi.h>
#include <native_drawing/drawing_bitmap.h>
#include <native_drawing/drawing_canvas.h>
#include <math.h>
#include <stdlib.h>
#include <napi/native_api.h>

typedef struct {
    uint32_t kind;
    float x, y, a, b;
    uint32_t mods;
    const uint8_t *text;
    size_t len;
} PcEvent;
extern void *jian_pc_open_canvas(uint32_t, uint32_t, float);
extern int32_t jian_pc_draw(void *, uint8_t *, size_t);
extern const char *jian_pc_web_views(void *);
extern int32_t jian_pc_event(void *, const PcEvent *);
extern void jian_pc_close(void *);

typedef struct Surface {
    ArkUI_NodeContentHandle content;
    ArkUI_NativeNodeAPI_1 *api;
    ArkUI_NodeHandle node;
    OH_Drawing_Bitmap *bitmap;
    uint32_t width, height;
    void *host;
    napi_env env;
    napi_ref owner;
    bool attached;
    struct Surface *next;
} Surface;

// Repaint requests from the compositor can replay the last immutable frame
// without advancing Rust timers, re-running the UI or crossing N-API.
static void paint(ArkUI_NodeCustomEvent *event) {
    Surface *s = OH_ArkUI_NodeCustomEvent_GetUserData(event);
    if (!s || !s->bitmap)
        return;
    ArkUI_DrawContext *ctx = OH_ArkUI_NodeCustomEvent_GetDrawContextInDraw(event);
    OH_Drawing_Canvas *canvas = ctx ? OH_ArkUI_DrawContext_GetCanvas(ctx) : NULL;
    if (canvas)
        OH_Drawing_CanvasDrawBitmap(canvas, s->bitmap, 0, 0);
}

static int32_t render(Surface *s) {
    if (!s->width || !s->height)
        return 0;
    OH_Drawing_Bitmap *frame = OH_Drawing_BitmapCreate();
    if (!frame)
        return -6;
    const OH_Drawing_BitmapFormat format = {COLOR_FORMAT_RGBA_8888, ALPHA_FORMAT_PREMUL};
    OH_Drawing_BitmapBuild(frame, s->width, s->height, &format);
    uint8_t *pixels = OH_Drawing_BitmapGetPixels(frame);
    int32_t result = pixels ? jian_pc_draw(s->host, pixels, (size_t)s->width * s->height * 4) : -6;
    if (result < 0) {
        OH_Drawing_BitmapDestroy(frame);
        return result;
    }
    if (s->bitmap)
        OH_Drawing_BitmapDestroy(s->bitmap);
    s->bitmap = frame;
    s->api->markDirty(s->node, NODE_NEED_RENDER);
    return result;
}

static void release(Surface *s) {
    if (s->node) {
        s->api->unregisterNodeCustomEvent(s->node, ARKUI_NODE_CUSTOM_EVENT_ON_DRAW);
        s->api->removeNodeCustomEventReceiver(s->node, paint);
        if (s->attached)
            OH_ArkUI_NodeContent_RemoveNode(s->content, s->node);
        s->api->disposeNode(s->node);
    }
    if (s->bitmap)
        OH_Drawing_BitmapDestroy(s->bitmap);
    if (s->host)
        jian_pc_close(s->host);
    if (s->owner)
        napi_delete_reference(s->env, s->owner);
    free(s);
}

static bool mount(Surface *s) {
    s->api = OH_ArkUI_QueryModuleInterfaceByName(ARKUI_NATIVE_NODE, "ArkUI_NativeNodeAPI_1");
    if (!s->api)
        return false;
    s->node = s->api->createNode(ARKUI_NODE_CUSTOM);
    if (!s->node)
        return false;
    const ArkUI_NumberValue full = {.f32 = 1.0f};
    const ArkUI_AttributeItem size = {.value = &full, .size = 1};
    if (s->api->setAttribute(s->node, NODE_WIDTH_PERCENT, &size) ||
        s->api->setAttribute(s->node, NODE_HEIGHT_PERCENT, &size) ||
        s->api->registerNodeCustomEvent(s->node, ARKUI_NODE_CUSTOM_EVENT_ON_DRAW, 0, s) ||
        s->api->addNodeCustomEventReceiver(s->node, paint) ||
        OH_ArkUI_NodeContent_AddNode(s->content, s->node))
        return false;
    s->attached = true;
    return true;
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
    if (napi_get_cb_info(env, info, &argc, argv, NULL, &owner) != napi_ok || argc != 8 || !owner)
        return -1;
    ArkUI_NodeContentHandle content = NULL;
    if (OH_ArkUI_GetNodeContentFromNapiValue(env, argv[0], &content) || !content)
        return -1;
    PcEvent ev = {0};
    if (napi_get_value_uint32(env, argv[1], &ev.kind) != napi_ok ||
        napi_get_value_uint32(env, argv[6], &ev.mods) != napi_ok)
        return -1;
    float *coords[] = {&ev.x, &ev.y, &ev.a, &ev.b};
    for (size_t i = 0; i < 4; i++) {
        double value;
        if (napi_get_value_double(env, argv[i + 2], &value) != napi_ok || !isfinite(value) ||
            fabs(value) > 1e7)
            return -1;
        *coords[i] = (float)value;
    }

    Surface **link = owner;
    while (*link && (*link)->content != content)
        link = &(*link)->next;
    if (ev.kind == 19) {
        if (*link) {
            Surface *s = *link;
            *link = s->next;
            release(s);
        }
        return 0;
    }
    if (ev.kind == 0 && !*link) {
        if (ev.x < 1 || ev.y < 1 || ev.a <= 0)
            return -1;
        Surface *s = calloc(1, sizeof *s);
        if (!s)
            return -6;
        s->env = env;
        s->content = content;
        s->width = (uint32_t)ev.x;
        s->height = (uint32_t)ev.y;
        if (napi_create_reference(env, argv[0], 1, &s->owner) != napi_ok || !mount(s)) {
            release(s);
            return -7;
        }
        s->host = jian_pc_open_canvas(s->width, s->height, ev.a);
        if (!s->host) {
            release(s);
            return -8;
        }
        *link = s;
        return 0;
    }
    if (!*link)
        return -9;
    if (ev.kind == 18)
        return render(*link);
    if (ev.kind == 0)
        ev.kind = 1;
    if (ev.kind == 1 && (ev.x < 0 || ev.y < 0))
        return -1;
    if (napi_get_value_string_utf8(env, argv[7], NULL, 0, &ev.len) != napi_ok || ev.len > 16u * 1024 * 1024)
        return -2;
    char *text = NULL;
    if (ev.len) {
        text = malloc(ev.len + 1);
        if (!text)
            return -6;
        if (napi_get_value_string_utf8(env, argv[7], text, ev.len + 1, &ev.len) != napi_ok) {
            free(text);
            return -2;
        }
        ev.text = (const uint8_t *)text;
    }
    int32_t result = jian_pc_event((*link)->host, &ev);
    free(text);
    if (ev.kind == 1 && result >= 0) {
        (*link)->width = (uint32_t)ev.x;
        (*link)->height = (uint32_t)ev.y;
    }
    return result;
}

static napi_value dispatch(napi_env env, napi_callback_info info) {
    napi_value result;
    if (napi_create_int32(env, send(env, info), &result) != napi_ok)
        return NULL;
    return result;
}

static napi_value web_views(napi_env env, napi_callback_info info) {
    napi_value arg, result;
    size_t argc = 1;
    void *owner = NULL;
    ArkUI_NodeContentHandle content = NULL;
    if (napi_get_cb_info(env, info, &argc, &arg, NULL, &owner) != napi_ok || argc != 1 || !owner ||
        OH_ArkUI_GetNodeContentFromNapiValue(env, arg, &content) || !content)
        return NULL;
    Surface *s = *(Surface **)owner;
    while (s && s->content != content)
        s = s->next;
    const char *json = s ? jian_pc_web_views(s->host) : NULL;
    if (napi_create_string_utf8(env, json ? json : "", NAPI_AUTO_LENGTH, &result) != napi_ok)
        return NULL;
    return result;
}

static napi_value init(napi_env env, napi_value exports) {
    Surface **owner = calloc(1, sizeof *owner);
    if (!owner)
        return NULL;
    if (napi_add_env_cleanup_hook(env, cleanup, owner) != napi_ok) {
        free(owner);
        return NULL;
    }
    napi_property_descriptor props[] = {
        {"dispatch", NULL, dispatch, NULL, NULL, NULL, napi_default, owner},
        {"webViews", NULL, web_views, NULL, NULL, NULL, napi_default, owner}};
    if (napi_define_properties(env, exports, 2, props) != napi_ok)
        return NULL;
    return exports;
}

static napi_module module = {.nm_version = 1, .nm_register_func = init, .nm_modname = "jian_pc"};
__attribute__((constructor)) static void register_module(void) { napi_module_register(&module); }
