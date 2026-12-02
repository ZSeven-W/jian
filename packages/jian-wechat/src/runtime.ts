import { createCanvasImageCache, ImageCache, renderFrameToCanvas2D } from "./canvas2d-renderer";
import {
  WeChatCanvas2DContext,
  WeChatCanvasNode,
  WeChatFramePayload,
  WeChatGlobalApi,
  WeChatImeOverlay,
  WeChatViewport,
} from "./protocol";
import { decodeUtf8, encodeUtf8 } from "./utf8";
import { instantiateJianWeChatWasm, JianWeChatExports, WasmSource } from "./wasm-loader";
import { dispatchWeChatHostRequests } from "./wx-services";

export interface JianWeChatSessionOptions {
  wasmSource: WasmSource;
  canvas: WeChatCanvasNode;
  viewport?: Partial<WeChatViewport>;
  darkMode?: boolean;
  wxApi?: WeChatGlobalApi;
  onImeOverlay?: (overlay: WeChatImeOverlay | null) => void;
  onWarnings?: (warnings: string[]) => void;
}

export class JianWeChatSession {
  private readonly exports: JianWeChatExports;
  private readonly handle: number;
  private readonly canvas: WeChatCanvasNode;
  private readonly ctx: WeChatCanvas2DContext;
  private readonly imageCache: ImageCache;
  private readonly wxApi?: WeChatGlobalApi;
  private readonly onImeOverlay?: (overlay: WeChatImeOverlay | null) => void;
  private readonly onWarnings?: (warnings: string[]) => void;
  private readonly measureCache = new Map<string, number>();
  private rafId: number | null = null;
  private destroyed = false;
  private lastImeJson = "";

  private constructor(
    exports: JianWeChatExports,
    handle: number,
    canvas: WeChatCanvasNode,
    ctx: WeChatCanvas2DContext,
    options: JianWeChatSessionOptions
  ) {
    this.exports = exports;
    this.handle = handle;
    this.canvas = canvas;
    this.ctx = ctx;
    this.imageCache = createCanvasImageCache(canvas);
    this.wxApi = options.wxApi;
    this.onImeOverlay = options.onImeOverlay;
    this.onWarnings = options.onWarnings;
  }

  static async create(options: JianWeChatSessionOptions): Promise<JianWeChatSession> {
    const vp: WeChatViewport = {
      width: options.viewport?.width || 375,
      height: options.viewport?.height || 667,
      dpr: options.viewport?.dpr || 2,
      safeTop: options.viewport?.safeTop || 0,
      safeBottom: options.viewport?.safeBottom || 0,
      safeLeft: options.viewport?.safeLeft || 0,
      safeRight: options.viewport?.safeRight || 0,
    };
    const ctx = options.canvas.getContext("2d");
    const measureCache = new Map<string, number>();

    const exports = await instantiateJianWeChatWasm(
      options.wasmSource,
      (text, family, fontSize, fontWeight, italic) => {
        const key = `${family}|${fontSize}|${fontWeight}|${italic ? 1 : 0}|${text}`;
        const hit = measureCache.get(key);
        if (hit !== undefined) {
          return hit;
        }
        ctx.save();
        ctx.font = `${italic ? "italic " : ""}${fontWeight} ${fontSize}px ${family || "sans-serif"}`;
        const w = ctx.measureText(text).width;
        ctx.restore();
        if (measureCache.size >= 4096) {
          measureCache.clear();
        }
        measureCache.set(key, w);
        return w;
      }
    );

    const handle = exports.jian_wx_create(vp.width, vp.height, vp.dpr);
    exports.jian_wx_set_viewport(
      handle,
      vp.width,
      vp.height,
      vp.dpr,
      vp.safeTop,
      vp.safeBottom,
      vp.safeLeft,
      vp.safeRight
    );
    if (options.darkMode) {
      exports.jian_wx_set_theme(handle, 1);
    }

    return new JianWeChatSession(exports, handle, options.canvas, ctx, options);
  }

  private assertAlive(): void {
    if (this.destroyed) {
      throw new Error("JianWeChatSession has been destroyed");
    }
  }

  private readLastError(): string {
    const ptr = this.exports.jian_wx_err_ptr(this.handle);
    const len = this.exports.jian_wx_err_len(this.handle);
    if (!ptr || len <= 0) {
      return "unknown jian-host-wechat error";
    }
    const heap = new Uint8Array(this.exports.memory.buffer);
    return decodeUtf8(heap.subarray(ptr, ptr + len));
  }

  private readOutputString(): string {
    const ptr = this.exports.jian_wx_out_ptr(this.handle);
    const len = this.exports.jian_wx_out_len(this.handle);
    if (!ptr || len <= 0) {
      return "";
    }
    const heap = new Uint8Array(this.exports.memory.buffer);
    return decodeUtf8(heap.subarray(ptr, ptr + len));
  }

  private withUtf8Arg<T>(text: string, fn: (ptr: number, len: number) => T): T {
    const bytes = encodeUtf8(text);
    const ptr = this.exports.jian_wx_alloc(bytes.length);
    try {
      if (bytes.length > 0) {
        new Uint8Array(this.exports.memory.buffer).set(bytes, ptr);
      }
      return fn(ptr, bytes.length);
    } finally {
      this.exports.jian_wx_dealloc(ptr, bytes.length);
    }
  }

  loadOp(opSource: string | Record<string, unknown>): void {
    this.assertAlive();
    const json = typeof opSource === "string" ? opSource : JSON.stringify(opSource);
    const rc = this.withUtf8Arg(json, (ptr, len) =>
      this.exports.jian_wx_load_op(this.handle, ptr, len)
    );
    if (rc !== 0) {
      throw new Error(`loadOp failed: ${this.readLastError()}`);
    }
  }

  setViewport(vp: WeChatViewport): void {
    this.assertAlive();
    const rc = this.exports.jian_wx_set_viewport(
      this.handle,
      vp.width,
      vp.height,
      vp.dpr,
      vp.safeTop,
      vp.safeBottom,
      vp.safeLeft,
      vp.safeRight
    );
    if (rc !== 0) {
      throw new Error(`setViewport failed: ${this.readLastError()}`);
    }
  }

  setTheme(dark: boolean): void {
    this.assertAlive();
    this.exports.jian_wx_set_theme(this.handle, dark ? 1 : 0);
  }

  dispatchPointer(
    kind: 0 | 1 | 2 | 3 | 4,
    pointerId: number,
    x: number,
    y: number,
    nowMs = Date.now()
  ): boolean {
    this.assertAlive();
    return this.exports.jian_wx_pointer_event(this.handle, kind, pointerId, x, y, nowMs) !== 0;
  }

  dispatchScroll(x: number, y: number, dx: number, dy: number, nowMs = Date.now()): boolean {
    this.assertAlive();
    return this.exports.jian_wx_scroll_event(this.handle, x, y, dx, dy, nowMs) !== 0;
  }

  dispatchImeInput(value: string, cursorUtf16: number, isComposing = false): boolean {
    this.assertAlive();
    return (
      this.withUtf8Arg(value, (ptr, len) =>
        this.exports.jian_wx_ime_input(
          this.handle,
          ptr,
          len,
          cursorUtf16,
          isComposing ? 1 : 0
        )
      ) !== 0
    );
  }

  dispatchImeConfirm(requestId: number, value: string, cancelled = false): boolean {
    this.assertAlive();
    return (
      this.withUtf8Arg(value, (ptr, len) =>
        this.exports.jian_wx_ime_confirm(
          this.handle,
          requestId,
          ptr,
          len,
          cancelled ? 1 : 0
        )
      ) !== 0
    );
  }

  dispatchImeBlur(): boolean {
    this.assertAlive();
    return this.exports.jian_wx_ime_blur(this.handle) !== 0;
  }

  deliverHostResponse(reqId: number, ok: boolean, payloadJson: string): boolean {
    this.assertAlive();
    return (
      this.withUtf8Arg(payloadJson, (ptr, len) =>
        this.exports.jian_wx_deliver_host_response(this.handle, reqId, ok ? 1 : 0, ptr, len)
      ) !== 0
    );
  }

  getStateSnapshot(): Record<string, unknown> {
    this.assertAlive();
    const len = this.exports.jian_wx_get_state_json(this.handle);
    if (len < 0) {
      throw new Error(`getStateSnapshot failed: ${this.readLastError()}`);
    }
    return JSON.parse(this.readOutputString()) as Record<string, unknown>;
  }

  pump(nowMs = Date.now()): WeChatFramePayload {
    this.assertAlive();
    const len = this.exports.jian_wx_pump_and_render(this.handle, nowMs);
    if (len < 0) {
      throw new Error(`pump failed: ${this.readLastError()}`);
    }
    const payload = JSON.parse(this.readOutputString()) as WeChatFramePayload;

    if (payload.needsPaint) {
      renderFrameToCanvas2D(this.ctx, payload, this.imageCache, () => {
        this.requestNextFrame();
      });
    }

    const imeJson = JSON.stringify(payload.imeOverlay || null);
    if (imeJson !== this.lastImeJson) {
      this.lastImeJson = imeJson;
      if (this.onImeOverlay) {
        this.onImeOverlay(payload.imeOverlay || null);
      }
    }

    if (payload.warnings.length > 0 && this.onWarnings) {
      this.onWarnings(payload.warnings);
    }

    if (payload.hostRequests.length > 0) {
      dispatchWeChatHostRequests(this.wxApi, payload.hostRequests, (reqId, ok, body) => {
        if (!this.destroyed) {
          this.deliverHostResponse(reqId, ok, body);
          this.requestNextFrame();
        }
      });
    }

    return payload;
  }

  requestNextFrame(): void {
    if (this.destroyed || this.rafId !== null || typeof this.canvas.requestAnimationFrame !== "function") {
      return;
    }
    this.rafId = this.canvas.requestAnimationFrame(() => {
      this.rafId = null;
      if (!this.destroyed) {
        this.pump(Date.now());
      }
    });
  }

  startLoop(): void {
    this.pump(Date.now());
    this.requestNextFrame();
  }

  destroy(): void {
    if (this.destroyed) {
      return;
    }
    this.destroyed = true;
    if (this.rafId !== null && typeof this.canvas.cancelAnimationFrame === "function") {
      this.canvas.cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }
    this.measureCache.clear();
    this.exports.jian_wx_destroy(this.handle);
  }
}
