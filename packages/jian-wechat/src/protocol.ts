export interface WeChatViewport {
  width: number;
  height: number;
  dpr: number;
  safeTop: number;
  safeBottom: number;
  safeLeft: number;
  safeRight: number;
}

export interface RgbaColor {
  r: number;
  g: number;
  b: number;
  a: number;
}

export interface CornerRadii {
  tl: number;
  tr: number;
  br: number;
  bl: number;
}

export interface StrokeStyle {
  color: RgbaColor;
  width: number;
}

export interface GradientStopWire {
  offset: number;
  color: RgbaColor;
}

export type PathStep =
  | { k: "m"; x: number; y: number }
  | { k: "l"; x: number; y: number }
  | { k: "q"; cx: number; cy: number; x: number; y: number }
  | { k: "c"; c1x: number; c1y: number; c2x: number; c2y: number; x: number; y: number }
  | { k: "z" };

export interface WeChatTextSpan {
  content: string;
  fontFamily: string;
  fontSize: number;
  fontWeight: number;
  italic: boolean;
  letterSpacing: number;
  color: RgbaColor;
}

export type WeChatDrawCmd =
  | { op: "pushClip"; x: number; y: number; w: number; h: number }
  | { op: "pushTransform"; m: [number, number, number, number, number, number] }
  | { op: "pop" }
  | { op: "pushLayer"; x: number; y: number; w: number; h: number }
  | { op: "pushOpacity"; alpha: number }
  | { op: "popLayer" }
  | { op: "applyBlur"; sigma: number }
  | { op: "applyShadow"; color: RgbaColor; dx: number; dy: number; blur: number; spread: number }
  | {
      op: "rect";
      x: number;
      y: number;
      w: number;
      h: number;
      fill?: RgbaColor | null;
      stroke?: StrokeStyle | null;
      opacity: number;
    }
  | {
      op: "roundedRect";
      x: number;
      y: number;
      w: number;
      h: number;
      radii: CornerRadii;
      fill?: RgbaColor | null;
      stroke?: StrokeStyle | null;
      opacity: number;
    }
  | {
      op: "path";
      steps: PathStep[];
      fill?: RgbaColor | null;
      stroke?: StrokeStyle | null;
      opacity: number;
    }
  | {
      op: "image";
      cacheKey: string;
      kind: string;
      src: string;
      x: number;
      y: number;
      w: number;
      h: number;
      opacity: number;
    }
  | {
      op: "text";
      content: string;
      fontFamily: string;
      fontSize: number;
      fontWeight: number;
      color: RgbaColor;
      x: number;
      y: number;
      maxWidth: number;
      align: string;
      lineHeight: number;
    }
  | {
      op: "richText";
      x: number;
      y: number;
      maxWidth: number;
      align: string;
      lineHeight: number;
      spans: WeChatTextSpan[];
    }
  | {
      op: "linearGradientRect";
      x: number;
      y: number;
      w: number;
      h: number;
      radii: CornerRadii;
      angleDeg: number;
      stops: GradientStopWire[];
      opacity: number;
      stroke?: StrokeStyle | null;
    }
  | {
      op: "radialGradientRect";
      x: number;
      y: number;
      w: number;
      h: number;
      radii: CornerRadii;
      cx: number;
      cy: number;
      radius: number;
      stops: GradientStopWire[];
      opacity: number;
      stroke?: StrokeStyle | null;
    }
  | {
      op: "meshGradientRect";
      x: number;
      y: number;
      w: number;
      h: number;
      radii: CornerRadii;
      rows: number;
      cols: number;
      colors: RgbaColor[];
      opacity: number;
      stroke?: StrokeStyle | null;
    }
  | {
      op: "shaderRect";
      x: number;
      y: number;
      w: number;
      h: number;
      radii: CornerRadii;
      fallback: RgbaColor;
      opacity: number;
      stroke?: StrokeStyle | null;
    }
  | {
      op: "shadowedRect";
      x: number;
      y: number;
      w: number;
      h: number;
      radii: CornerRadii;
      color: RgbaColor;
      dx: number;
      dy: number;
      blur: number;
      spread: number;
    }
  | {
      op: "icon";
      x: number;
      y: number;
      w: number;
      h: number;
      name: string;
      family?: string | null;
      color: RgbaColor;
    };

export interface WeChatImeOverlay {
  visible: boolean;
  nodeId: string;
  x: number;
  y: number;
  width: number;
  height: number;
  value: string;
  multiline: boolean;
  password: boolean;
  numeric: boolean;
  fontSize: number;
  cursorUtf16: number;
  returnKeyHint: string;
}

export type WeChatHostRequest =
  | {
      type: "networkRequest";
      id: number;
      url: string;
      method: string;
      headers: Record<string, string>;
      body?: unknown;
      timeoutMs?: number | null;
    }
  | { type: "storageGet"; id: number; key: string }
  | { type: "storageSet"; id: number; key: string; value: unknown }
  | { type: "storageDelete"; id: number; key: string }
  | { type: "storageClear"; id: number }
  | { type: "storageKeys"; id: number }
  | { type: "clipboardRead"; id: number }
  | { type: "clipboardWrite"; id: number; text: string }
  | { type: "toast"; message: string; level: string; durationMs: number }
  | { type: "alert"; title: string; message: string }
  | { type: "confirm"; id: number; title: string; message: string }
  | { type: "navigate"; action: string; path: string }
  | { type: "openUrl"; url: string }
  | { type: "imageFetch"; id: number; url: string }
  | { type: "imeControl"; op: string; requestId: number };

export interface WeChatFramePayload {
  needsPaint: boolean;
  nextWakeMs?: number | null;
  clearColor: number;
  viewport: WeChatViewport;
  commands: WeChatDrawCmd[];
  imeOverlay?: WeChatImeOverlay | null;
  hostRequests: WeChatHostRequest[];
  warnings: string[];
}

export interface WeChatCanvasGradient {
  addColorStop(offset: number, color: string): void;
}

export interface WeChatCanvasImage {
  src: string;
  width: number;
  height: number;
  onload?: (() => void) | null;
  onerror?: ((err?: unknown) => void) | null;
}

export interface WeChatCanvas2DContext {
  fillStyle: string | WeChatCanvasGradient;
  strokeStyle: string | WeChatCanvasGradient;
  lineWidth: number;
  globalAlpha: number;
  font: string;
  textAlign: string;
  textBaseline: string;
  shadowColor: string;
  shadowBlur: number;
  shadowOffsetX: number;
  shadowOffsetY: number;
  save(): void;
  restore(): void;
  translate(x: number, y: number): void;
  scale(x: number, y: number): void;
  rotate?(angle: number): void;
  transform?(a: number, b: number, c: number, d: number, e: number, f: number): void;
  beginPath(): void;
  closePath(): void;
  moveTo(x: number, y: number): void;
  lineTo(x: number, y: number): void;
  quadraticCurveTo(cpx: number, cpy: number, x: number, y: number): void;
  bezierCurveTo(
    cp1x: number,
    cp1y: number,
    cp2x: number,
    cp2y: number,
    x: number,
    y: number
  ): void;
  arcTo(x1: number, y1: number, x2: number, y2: number, radius: number): void;
  arc(
    x: number,
    y: number,
    radius: number,
    startAngle: number,
    endAngle: number,
    counterclockwise?: boolean
  ): void;
  rect(x: number, y: number, w: number, h: number): void;
  clip(): void;
  fill(): void;
  stroke(): void;
  clearRect(x: number, y: number, w: number, h: number): void;
  fillRect(x: number, y: number, w: number, h: number): void;
  fillText(text: string, x: number, y: number, maxWidth?: number): void;
  measureText(text: string): { width: number };
  createLinearGradient(x0: number, y0: number, x1: number, y1: number): WeChatCanvasGradient;
  createRadialGradient(
    x0: number,
    y0: number,
    r0: number,
    x1: number,
    y1: number,
    r1: number
  ): WeChatCanvasGradient;
  drawImage?(image: unknown, dx: number, dy: number, dw: number, dh: number): void;
}

export interface WeChatCanvasNode {
  width: number;
  height: number;
  getContext(type: "2d"): WeChatCanvas2DContext;
  requestAnimationFrame?(cb: (ts?: number) => void): number;
  cancelAnimationFrame?(id: number): void;
  createImage?(): WeChatCanvasImage;
}

export interface WeChatCallbackResult<T = unknown> {
  data?: T;
  errMsg?: string;
}

export interface WeChatGlobalApi {
  request?(opts: {
    url: string;
    method?: string;
    header?: Record<string, string>;
    data?: unknown;
    timeout?: number;
    success?: (res: { statusCode: number; header?: Record<string, string>; data: unknown }) => void;
    fail?: (err: { errMsg?: string }) => void;
  }): void;
  getStorage?(opts: {
    key: string;
    success?: (res: { data: unknown }) => void;
    fail?: (err: { errMsg?: string }) => void;
  }): void;
  setStorage?(opts: {
    key: string;
    data: unknown;
    success?: () => void;
    fail?: (err: { errMsg?: string }) => void;
  }): void;
  removeStorage?(opts: {
    key: string;
    success?: () => void;
    fail?: (err: { errMsg?: string }) => void;
  }): void;
  clearStorage?(opts: { success?: () => void; fail?: (err: { errMsg?: string }) => void }): void;
  getStorageInfo?(opts: {
    success?: (res: { keys: string[] }) => void;
    fail?: (err: { errMsg?: string }) => void;
  }): void;
  getClipboardData?(opts: {
    success?: (res: { data: string }) => void;
    fail?: (err: { errMsg?: string }) => void;
  }): void;
  setClipboardData?(opts: {
    data: string;
    success?: () => void;
    fail?: (err: { errMsg?: string }) => void;
  }): void;
  showToast?(opts: { title: string; icon?: string; duration?: number }): void;
  showModal?(opts: {
    title?: string;
    content: string;
    showCancel?: boolean;
    success?: (res: { confirm: boolean; cancel: boolean }) => void;
    fail?: (err: { errMsg?: string }) => void;
  }): void;
  navigateTo?(opts: { url: string }): void;
  redirectTo?(opts: { url: string }): void;
  navigateBack?(opts?: { delta?: number }): void;
  downloadFile?(opts: {
    url: string;
    success?: (res: { statusCode: number; tempFilePath: string }) => void;
    fail?: (err: { errMsg?: string }) => void;
  }): void;
  getFileSystemManager?(): {
    readFile?(opts: {
      filePath: string;
      encoding?: string;
      success?: (res: { data: string | ArrayBuffer }) => void;
      fail?: (err: { errMsg?: string }) => void;
    }): void;
  };
}
