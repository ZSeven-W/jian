import { decodeUtf8 } from "./utf8";

export interface WasmMemoryLike {
  buffer: ArrayBuffer;
}

export interface WasmInstantiatedSource {
  instance: {
    exports: Record<string, unknown>;
  };
}

export interface JianWeChatExports {
  memory: WasmMemoryLike;
  jian_wx_alloc(len: number): number;
  jian_wx_dealloc(ptr: number, len: number): void;
  jian_wx_create(width: number, height: number, dpr: number): number;
  jian_wx_destroy(handle: number): void;
  jian_wx_load_op(handle: number, ptr: number, len: number): number;
  jian_wx_set_viewport(
    handle: number,
    width: number,
    height: number,
    dpr: number,
    safeTop: number,
    safeBottom: number,
    safeLeft: number,
    safeRight: number
  ): number;
  jian_wx_set_theme(handle: number, dark: number): void;
  jian_wx_pointer_event(
    handle: number,
    kind: number,
    pointerId: number,
    x: number,
    y: number,
    nowMs: number
  ): number;
  jian_wx_scroll_event(
    handle: number,
    x: number,
    y: number,
    dx: number,
    dy: number,
    nowMs: number
  ): number;
  jian_wx_ime_input(
    handle: number,
    ptr: number,
    len: number,
    cursor: number,
    isComposing: number
  ): number;
  jian_wx_ime_confirm(
    handle: number,
    requestId: number,
    ptr: number,
    len: number,
    cancelled: number
  ): number;
  jian_wx_ime_blur(handle: number): number;
  jian_wx_deliver_host_response(
    handle: number,
    reqId: number,
    ok: number,
    ptr: number,
    len: number
  ): number;
  jian_wx_pump_and_render(handle: number, nowMs: number): number;
  jian_wx_get_state_json(handle: number): number;
  jian_wx_out_ptr(handle: number): number;
  jian_wx_out_len(handle: number): number;
  jian_wx_err_ptr(handle: number): number;
  jian_wx_err_len(handle: number): number;
}

export type MeasureTextCallback = (
  text: string,
  family: string,
  fontSize: number,
  fontWeight: number,
  italic: boolean
) => number;

export type WasmSource = string | ArrayBuffer | Uint8Array;

declare const WebAssembly:
  | {
      instantiate(
        bytes: ArrayBuffer | Uint8Array,
        imports?: Record<string, Record<string, unknown>>
      ): Promise<WasmInstantiatedSource>;
    }
  | undefined;

declare const WXWebAssembly:
  | {
      instantiate(
        path: string,
        imports?: Record<string, Record<string, unknown>>
      ): Promise<WasmInstantiatedSource>;
    }
  | undefined;

/**
 * Instantiate `jian_host_wechat` WASM in either WeChat Mini Program (`WXWebAssembly`
 * with a `.wasm.br` package path) or standard Node / Bun `WebAssembly` with raw bytes.
 */
export async function instantiateJianWeChatWasm(
  source: WasmSource,
  measureFn: MeasureTextCallback
): Promise<JianWeChatExports> {
  let memoryRef: WasmMemoryLike | null = null;

  const imports = {
    env: {
      jian_wx_measure_text(
        textPtr: number,
        textLen: number,
        familyPtr: number,
        familyLen: number,
        fontSize: number,
        fontWeight: number,
        italic: number
      ): number {
        if (!memoryRef) {
          return Math.max(0, textLen) * fontSize * 0.55;
        }
        const heap = new Uint8Array(memoryRef.buffer);
        const text =
          textLen > 0 ? decodeUtf8(heap.subarray(textPtr, textPtr + textLen)) : "";
        const family =
          familyLen > 0
            ? decodeUtf8(heap.subarray(familyPtr, familyPtr + familyLen))
            : "sans-serif";
        const width = measureFn(text, family, fontSize, fontWeight, italic !== 0);
        return Number.isFinite(width) && width > 0 ? width : 0;
      },
    },
  };

  let instantiated: WasmInstantiatedSource;
  if (typeof source === "string") {
    if (typeof WXWebAssembly === "undefined" || typeof WXWebAssembly.instantiate !== "function") {
      throw new Error(
        "WXWebAssembly is unavailable for string path instantiation; pass ArrayBuffer/Uint8Array bytes in Node/Bun."
      );
    }
    instantiated = await WXWebAssembly.instantiate(source, imports);
  } else {
    if (typeof WebAssembly === "undefined" || typeof WebAssembly.instantiate !== "function") {
      throw new Error("WebAssembly is unavailable for binary instantiation.");
    }
    instantiated = await WebAssembly.instantiate(source, imports);
  }

  const rawExports = instantiated.instance.exports as unknown as JianWeChatExports;
  memoryRef = rawExports.memory;
  return rawExports;
}
