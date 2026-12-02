/**
 * Jian WeChat Mini Program session controller (`WXWebAssembly` + `<canvas type="2d">`).
 */
"use strict";

const { encodeUtf8, decodeUtf8 } = require("./utf8");
const { formatCssFont, createCanvasImageCache, renderFrameToCanvas2D } = require("./canvas2d");
const { dispatchWeChatHostRequests } = require("./wx-services");

async function instantiateJianWeChatWasm(source, measureFn) {
  let memoryRef = null;
  const imports = {
    env: {
      jian_wx_measure_text(textPtr, textLen, familyPtr, familyLen, fontSize, fontWeight, italic) {
        if (!memoryRef) return Math.max(0, textLen) * fontSize * 0.55;
        const heap = new Uint8Array(memoryRef.buffer);
        const text = textLen > 0 ? decodeUtf8(heap.subarray(textPtr, textPtr + textLen)) : "";
        const family =
          familyLen > 0 ? decodeUtf8(heap.subarray(familyPtr, familyPtr + familyLen)) : "sans-serif";
        const width = measureFn(text, family, fontSize, fontWeight, italic !== 0);
        return Number.isFinite(width) && width > 0 ? width : 0;
      },
    },
  };
  let instantiated;
  if (typeof source === "string") {
    if (typeof WXWebAssembly === "undefined" || typeof WXWebAssembly.instantiate !== "function") {
      throw new Error("WXWebAssembly is unavailable for path instantiation");
    }
    instantiated = await WXWebAssembly.instantiate(source, imports);
  } else {
    instantiated = await WebAssembly.instantiate(source, imports);
  }
  const exportsObj = instantiated.instance.exports;
  memoryRef = exportsObj.memory;
  return exportsObj;
}

class JianWeChatSession {
  constructor(exportsObj, handle, canvas, ctx, options) {
    this.exports = exportsObj;
    this.handle = handle;
    this.canvas = canvas;
    this.ctx = ctx;
    this.imageCache = createCanvasImageCache(canvas);
    this.wxApi = options.wxApi;
    this.onImeOverlay = options.onImeOverlay;
    this.onWarnings = options.onWarnings;
    this.rafId = null;
    this.destroyed = false;
    this.lastImeJson = "";
  }

  static async create(options) {
    const vp = Object.assign(
      { width: 375, height: 667, dpr: 2, safeTop: 0, safeBottom: 0, safeLeft: 0, safeRight: 0 },
      options.viewport || {}
    );
    const ctx = options.canvas.getContext("2d");
    const measureCache = new Map();
    const exportsObj = await instantiateJianWeChatWasm(
      options.wasmSource,
      (text, family, fontSize, fontWeight, italic) => {
        const key = family + "|" + fontSize + "|" + fontWeight + "|" + (italic ? 1 : 0) + "|" + text;
        const hit = measureCache.get(key);
        if (hit !== undefined) return hit;
        ctx.save();
        ctx.font = formatCssFont(family, fontSize, fontWeight, italic);
        const w = ctx.measureText(text).width;
        ctx.restore();
        if (measureCache.size >= 4096) measureCache.clear();
        measureCache.set(key, w);
        return w;
      }
    );
    const handle = exportsObj.jian_wx_create(vp.width, vp.height, vp.dpr);
    exportsObj.jian_wx_set_viewport(
      handle,
      vp.width,
      vp.height,
      vp.dpr,
      vp.safeTop,
      vp.safeBottom,
      vp.safeLeft,
      vp.safeRight
    );
    if (options.darkMode) exportsObj.jian_wx_set_theme(handle, 1);
    return new JianWeChatSession(exportsObj, handle, options.canvas, ctx, options);
  }

  _withUtf8Arg(text, fn) {
    const bytes = encodeUtf8(text);
    const ptr = this.exports.jian_wx_alloc(bytes.length);
    try {
      if (bytes.length > 0) new Uint8Array(this.exports.memory.buffer).set(bytes, ptr);
      return fn(ptr, bytes.length);
    } finally {
      this.exports.jian_wx_dealloc(ptr, bytes.length);
    }
  }

  _readOutput() {
    const ptr = this.exports.jian_wx_out_ptr(this.handle);
    const len = this.exports.jian_wx_out_len(this.handle);
    if (!ptr || len <= 0) return "";
    return decodeUtf8(new Uint8Array(this.exports.memory.buffer).subarray(ptr, ptr + len));
  }

  _readError() {
    const ptr = this.exports.jian_wx_err_ptr(this.handle);
    const len = this.exports.jian_wx_err_len(this.handle);
    if (!ptr || len <= 0) return "unknown jian-host-wechat error";
    return decodeUtf8(new Uint8Array(this.exports.memory.buffer).subarray(ptr, ptr + len));
  }

  loadOp(opSource) {
    const json = typeof opSource === "string" ? opSource : JSON.stringify(opSource);
    const rc = this._withUtf8Arg(json, (p, l) => this.exports.jian_wx_load_op(this.handle, p, l));
    if (rc !== 0) throw new Error("loadOp failed: " + this._readError());
  }

  setViewport(vp) {
    const rc = this.exports.jian_wx_set_viewport(
      this.handle,
      vp.width,
      vp.height,
      vp.dpr,
      vp.safeTop || 0,
      vp.safeBottom || 0,
      vp.safeLeft || 0,
      vp.safeRight || 0
    );
    if (rc !== 0) throw new Error("setViewport failed: " + this._readError());
  }

  setTheme(dark) {
    this.exports.jian_wx_set_theme(this.handle, dark ? 1 : 0);
  }

  dispatchPointer(kind, pointerId, x, y, nowMs) {
    return (
      this.exports.jian_wx_pointer_event(
        this.handle,
        kind,
        pointerId,
        x,
        y,
        nowMs === undefined ? Date.now() : nowMs
      ) !== 0
    );
  }

  dispatchScroll(x, y, dx, dy, nowMs) {
    return (
      this.exports.jian_wx_scroll_event(
        this.handle,
        x,
        y,
        dx,
        dy,
        nowMs === undefined ? Date.now() : nowMs
      ) !== 0
    );
  }

  dispatchImeInput(value, cursorUtf16, isComposing) {
    return (
      this._withUtf8Arg(value, (p, l) =>
        this.exports.jian_wx_ime_input(this.handle, p, l, cursorUtf16, isComposing ? 1 : 0)
      ) !== 0
    );
  }

  dispatchImeConfirm(requestId, value, cancelled) {
    return (
      this._withUtf8Arg(value, (p, l) =>
        this.exports.jian_wx_ime_confirm(this.handle, requestId, p, l, cancelled ? 1 : 0)
      ) !== 0
    );
  }

  dispatchImeBlur() {
    return this.exports.jian_wx_ime_blur(this.handle) !== 0;
  }

  deliverHostResponse(reqId, ok, payloadJson) {
    return (
      this._withUtf8Arg(payloadJson, (p, l) =>
        this.exports.jian_wx_deliver_host_response(this.handle, reqId, ok ? 1 : 0, p, l)
      ) !== 0
    );
  }

  getStateSnapshot() {
    const len = this.exports.jian_wx_get_state_json(this.handle);
    if (len < 0) throw new Error("getStateSnapshot failed: " + this._readError());
    return JSON.parse(this._readOutput());
  }

  pump(nowMs) {
    if (this.destroyed) throw new Error("JianWeChatSession destroyed");
    const len = this.exports.jian_wx_pump_and_render(
      this.handle,
      nowMs === undefined ? Date.now() : nowMs
    );
    if (len < 0) throw new Error("pump failed: " + this._readError());
    const payload = JSON.parse(this._readOutput());
    if (payload.needsPaint) {
      renderFrameToCanvas2D(this.ctx, payload, this.imageCache, () => this.requestNextFrame());
    }
    const imeJson = JSON.stringify(payload.imeOverlay || null);
    if (imeJson !== this.lastImeJson) {
      this.lastImeJson = imeJson;
      if (this.onImeOverlay) this.onImeOverlay(payload.imeOverlay || null);
    }
    if (payload.warnings && payload.warnings.length > 0 && this.onWarnings) {
      this.onWarnings(payload.warnings);
    }
    if (payload.hostRequests && payload.hostRequests.length > 0) {
      dispatchWeChatHostRequests(this.wxApi, payload.hostRequests, (reqId, ok, body) => {
        if (!this.destroyed) {
          this.deliverHostResponse(reqId, ok, body);
          this.requestNextFrame();
        }
      });
    }
    return payload;
  }

  requestNextFrame() {
    if (this.destroyed || this.rafId !== null || typeof this.canvas.requestAnimationFrame !== "function") {
      return;
    }
    this.rafId = this.canvas.requestAnimationFrame(() => {
      this.rafId = null;
      if (!this.destroyed) this.pump(Date.now());
    });
  }

  startLoop() {
    this.pump(Date.now());
    this.requestNextFrame();
  }

  destroy() {
    if (this.destroyed) return;
    this.destroyed = true;
    if (this.rafId !== null && typeof this.canvas.cancelAnimationFrame === "function") {
      this.canvas.cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }
    this.exports.jian_wx_destroy(this.handle);
  }
}

module.exports = {
  JianWeChatSession,
  encodeUtf8,
  decodeUtf8,
  instantiateJianWeChatWasm,
  renderFrameToCanvas2D,
  dispatchWeChatHostRequests,
};
