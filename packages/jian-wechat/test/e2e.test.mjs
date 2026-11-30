import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const tsSdk = require("../dist/index.js");
const sampleSdk = require("../../../packaging/wechat-miniprogram/lib/jian-wechat.js");

const WASM_PATH =
  process.env.JIAN_WECHAT_WASM ||
  path.resolve("/tmp/jian-wechat-dist/jian_host_wechat.wasm");

const DEMO_DOC = {
  formatVersion: "1.0",
  version: "1.0.0",
  id: "wx-e2e",
  app: {
    name: "WeChat E2E",
    version: "0.1.0",
    id: "wx-e2e",
    capabilities: ["storage", "network", "clipboard", "notifications"],
  },
  state: {
    count: { type: "int", default: 0 },
    username: { type: "string", default: "" },
  },
  children: [
    {
      type: "frame",
      id: "root",
      x: 0,
      y: 0,
      width: 375,
      height: 667,
      fill: [{ type: "solid", color: "#f8fafc" }],
      children: [
        {
          type: "rectangle",
          id: "hero",
          x: 16,
          y: 16,
          width: 343,
          height: 96,
          cornerRadius: 12,
          fill: [
            {
              type: "linear_gradient",
              angle: 90,
              stops: [
                { offset: 0, color: "#2563eb" },
                { offset: 1, color: "#7c3aed" },
              ],
            },
          ],
        },
        {
          type: "text",
          id: "counter-label",
          x: 20,
          y: 130,
          width: 335,
          height: 40,
          content: "Count: 0",
          fontSize: 24,
          fontWeight: 700,
          fill: [{ type: "solid", color: "#0f172a" }],
          bindings: { content: "`Count: ${$app.count}`" },
        },
        {
          type: "rectangle",
          id: "inc-btn",
          x: 20,
          y: 190,
          width: 200,
          height: 56,
          cornerRadius: 10,
          fill: [{ type: "solid", color: "#2563eb" }],
          events: {
            onTap: [
              { set: { "$app.count": "$app.count + 1" } },
              { storage_set: { last_count: "$app.count" } },
              { toast: { message: "'Tapped!'", level: "success" } },
            ],
          },
        },
        {
          type: "text_input",
          id: "name-input",
          x: 20,
          y: 270,
          width: 320,
          height: 44,
          placeholder: "Enter name",
          fontSize: 16,
          bindings: { "bind:value": "$app.username" },
        },
        {
          type: "icon_font",
          id: "star-icon",
          x: 320,
          y: 28,
          width: 24,
          height: 24,
          iconFontName: "star",
          fill: [{ type: "solid", color: "#ffffff" }],
        },
      ],
    },
  ],
};

function createMockCanvas() {
  const ops = [];
  const texts = [];
  const ctx = {
    fillStyle: "#000000",
    strokeStyle: "#000000",
    lineWidth: 1,
    globalAlpha: 1,
    font: "400 14px sans-serif",
    textAlign: "left",
    textBaseline: "top",
    shadowColor: "transparent",
    shadowBlur: 0,
    shadowOffsetX: 0,
    shadowOffsetY: 0,
    save() {
      ops.push("save");
    },
    restore() {
      ops.push("restore");
    },
    translate(x, y) {
      ops.push(["translate", x, y]);
    },
    scale(x, y) {
      ops.push(["scale", x, y]);
    },
    rotate(a) {
      ops.push(["rotate", a]);
    },
    transform(a, b, c, d, e, f) {
      ops.push(["transform", a, b, c, d, e, f]);
    },
    beginPath() {
      ops.push("beginPath");
    },
    closePath() {
      ops.push("closePath");
    },
    moveTo(x, y) {
      ops.push(["moveTo", x, y]);
    },
    lineTo(x, y) {
      ops.push(["lineTo", x, y]);
    },
    quadraticCurveTo() {},
    bezierCurveTo() {},
    arcTo(x1, y1, x2, y2, r) {
      ops.push(["arcTo", x1, y1, x2, y2, r]);
    },
    arc(x, y, r) {
      ops.push(["arc", x, y, r]);
    },
    rect(x, y, w, h) {
      ops.push(["rect", x, y, w, h]);
    },
    clip() {
      ops.push("clip");
    },
    fill() {
      ops.push(["fill", typeof this.fillStyle === "string" ? this.fillStyle : "gradient"]);
    },
    stroke() {
      ops.push("stroke");
    },
    clearRect(x, y, w, h) {
      ops.push(["clearRect", x, y, w, h]);
    },
    fillRect(x, y, w, h) {
      ops.push(["fillRect", x, y, w, h]);
    },
    fillText(text, x, y) {
      texts.push(text);
      ops.push(["fillText", text, x, y]);
    },
    measureText(text) {
      return { width: text.length * 10 };
    },
    createLinearGradient() {
      return {
        addColorStop() {},
      };
    },
    createRadialGradient() {
      return {
        addColorStop() {},
      };
    },
  };
  return {
    ops,
    texts,
    canvas: {
      width: 750,
      height: 1334,
      getContext(kind) {
        assert.equal(kind, "2d");
        return ctx;
      },
    },
  };
}

function createMockWx() {
  const storage = new Map();
  const toasts = [];
  const storageWrites = [];
  const pendingCallbacks = [];
  return {
    storage,
    toasts,
    storageWrites,
    flushAsync() {
      while (pendingCallbacks.length > 0) {
        pendingCallbacks.shift()();
      }
    },
    api: {
      setStorage(opts) {
        storageWrites.push({ key: opts.key, data: opts.data });
        storage.set(opts.key, opts.data);
        pendingCallbacks.push(() => opts.success && opts.success());
      },
      getStorage(opts) {
        const val = storage.get(opts.key);
        if (val !== undefined) {
          opts.success && opts.success({ data: val });
        } else {
          opts.fail && opts.fail({ errMsg: "not found" });
        }
      },
      showToast(opts) {
        toasts.push(opts);
      },
    },
  };
}

async function runSdkFlow(sdk, wasmBytes) {
  assert.equal(sdk.decodeUtf8(sdk.encodeUtf8("微信小程序 🚀")), "微信小程序 🚀");

  const { ops, texts, canvas } = createMockCanvas();
  const wxMock = createMockWx();
  const imeEvents = [];

  const session = await sdk.JianWeChatSession.create({
    wasmSource: wasmBytes,
    canvas,
    viewport: {
      width: 375,
      height: 667,
      dpr: 2,
      safeTop: 47,
      safeBottom: 34,
      safeLeft: 0,
      safeRight: 0,
    },
    wxApi: wxMock.api,
    onImeOverlay(overlay) {
      imeEvents.push(overlay);
    },
  });

  session.loadOp(DEMO_DOC);
  const first = session.pump(10);
  assert.equal(first.needsPaint, true);
  assert.ok(texts.includes("Count: 0"), `expected Count: 0 in ${JSON.stringify(texts)}`);
  assert.ok(
    ops.some((entry) => Array.isArray(entry) && entry[0] === "fill" && entry[1] === "gradient"),
    "expected gradient rect fill on Canvas 2D"
  );

  // Tap inc-btn -> updates $app.count, calls wx.setStorage, then resolves to trigger wx.showToast
  session.dispatchPointer(0, 1, 80, 215, 20);
  session.dispatchPointer(2, 1, 80, 215, 50);
  const afterTap = session.pump(60);
  assert.equal(afterTap.needsPaint, true);
  assert.ok(texts.includes("Count: 1"), "expected reactive Count: 1 text after tap");
  assert.equal(wxMock.storageWrites.length, 1);
  assert.equal(wxMock.storageWrites[0].key, "last_count");
  assert.equal(wxMock.storageWrites[0].data, 1);

  wxMock.flushAsync();
  const settled = session.pump(80);
  assert.ok(settled);
  assert.equal(wxMock.toasts.length, 1);
  assert.equal(wxMock.toasts[0].title, "Tapped!");
  assert.equal(wxMock.toasts[0].icon, "success");

  // Tap name-input -> shows IME overlay -> type CJK -> blur hides IME overlay
  session.dispatchPointer(0, 1, 100, 290, 100);
  session.dispatchPointer(2, 1, 100, 290, 130);
  session.pump(140);
  assert.ok(imeEvents.at(-1)?.visible);
  assert.equal(imeEvents.at(-1)?.nodeId, "name-input");

  assert.equal(session.dispatchImeInput("微信小程序", 5, false), true);
  session.pump(160);
  assert.equal(imeEvents.at(-1)?.value, "微信小程序");

  assert.equal(session.dispatchImeBlur(), true);
  session.pump(180);
  assert.equal(imeEvents.at(-1), null);

  // Safe area + dark mode theme switch + snapshot check
  session.setViewport({
    width: 390,
    height: 844,
    dpr: 3,
    safeTop: 59,
    safeBottom: 34,
    safeLeft: 0,
    safeRight: 0,
  });
  session.setTheme(true);
  const themed = session.pump(200);
  assert.equal(themed.clearColor, 0x111827ff);

  const snapshot = session.getStateSnapshot();
  assert.equal(snapshot.app.count, 1);
  assert.equal(snapshot.app.username, "微信小程序");
  assert.equal(snapshot.viewport.safeTop, 59);

  session.destroy();
}

test("packages/jian-wechat TypeScript SDK runs real WASM E2E", async () => {
  const wasmBytes = fs.readFileSync(WASM_PATH);
  await runSdkFlow(tsSdk, wasmBytes);
});

test("packaging/wechat-miniprogram/lib/jian-wechat.js runs real WASM E2E", async () => {
  const wasmBytes = fs.readFileSync(WASM_PATH);
  await runSdkFlow(sampleSdk, wasmBytes);
});
