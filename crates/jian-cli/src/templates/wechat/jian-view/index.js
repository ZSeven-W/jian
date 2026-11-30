const { JianWeChatSession } = require("../../lib/jian-wechat");

function readWindowMetrics() {
  const info =
    typeof wx.getWindowInfo === "function" ? wx.getWindowInfo() : wx.getSystemInfoSync();
  const width = info.windowWidth || 375;
  const height = info.windowHeight || 667;
  const dpr = info.pixelRatio || 2;
  const sa = info.safeArea || { top: 0, bottom: height, left: 0, right: width };
  return {
    width,
    height,
    dpr,
    safeTop: Math.max(0, sa.top || 0),
    safeBottom: Math.max(0, height - (sa.bottom || height)),
    safeLeft: Math.max(0, sa.left || 0),
    safeRight: Math.max(0, width - (sa.right || width)),
    theme: info.theme || "light",
  };
}

Component({
  properties: {
    opSource: { type: null, value: null },
    wasmPath: { type: String, value: "/wasm/jian_host_wechat.wasm.br" },
    theme: { type: String, value: "auto" },
  },

  data: {
    imeOverlay: null,
  },

  observers: {
    opSource(nextDoc) {
      if (this._session && nextDoc) {
        this._session.loadOp(nextDoc);
        this._session.pump(Date.now());
      }
    },
    theme(nextTheme) {
      if (this._session) {
        const isDark = nextTheme === "dark" || (nextTheme === "auto" && this._systemDark);
        this._session.setTheme(isDark);
        this._session.pump(Date.now());
      }
    },
  },

  lifetimes: {
    ready() {
      this._initCanvas();
    },
    detached() {
      if (this._themeUnsub && typeof wx.offThemeChange === "function") {
        wx.offThemeChange(this._themeUnsub);
      }
      if (this._session) {
        this._session.destroy();
        this._session = null;
      }
    },
  },

  methods: {
    _initCanvas() {
      const metrics = readWindowMetrics();
      this._systemDark = metrics.theme === "dark";
      const query = wx.createSelectorQuery().in(this);
      query
        .select("#jian-canvas")
        .fields({ node: true, size: true, rect: true })
        .exec(async (res) => {
          const item = res && res[0];
          if (!item || !item.node) {
            this.triggerEvent("error", { message: "Failed to acquire Canvas 2D node" });
            return;
          }
          const canvas = item.node;
          const width = item.width || metrics.width;
          const height = item.height || metrics.height;
          this._canvasLeft = item.left || 0;
          this._canvasTop = item.top || 0;
          canvas.width = Math.round(width * metrics.dpr);
          canvas.height = Math.round(height * metrics.dpr);

          try {
            const darkMode =
              this.data.theme === "dark" || (this.data.theme === "auto" && this._systemDark);
            const session = await JianWeChatSession.create({
              wasmSource: this.data.wasmPath,
              canvas,
              viewport: {
                width,
                height,
                dpr: metrics.dpr,
                safeTop: metrics.safeTop,
                safeBottom: metrics.safeBottom,
                safeLeft: metrics.safeLeft,
                safeRight: metrics.safeRight,
              },
              darkMode,
              wxApi: wx,
              onImeOverlay: (overlay) => this.setData({ imeOverlay: overlay }),
              onWarnings: (warnings) => this.triggerEvent("warning", { warnings }),
            });
            this._session = session;
            if (this.data.opSource) {
              session.loadOp(this.data.opSource);
            }
            session.startLoop();
            if (typeof wx.onThemeChange === "function") {
              this._themeUnsub = (ev) => {
                this._systemDark = ev && ev.theme === "dark";
                if (this.data.theme === "auto" && this._session) {
                  this._session.setTheme(this._systemDark);
                  this._session.requestNextFrame();
                }
              };
              wx.onThemeChange(this._themeUnsub);
            }
            this.triggerEvent("ready", { width, height, dpr: metrics.dpr });
          } catch (err) {
            this.triggerEvent("error", { message: err && err.message ? err.message : String(err) });
          }
        });
    },

    _dispatchTouches(kind, e) {
      if (!this._session || !e || !e.changedTouches) return;
      const ox = this._canvasLeft || 0;
      const oy = this._canvasTop || 0;
      for (let i = 0; i < e.changedTouches.length; i += 1) {
        const t = e.changedTouches[i];
        const pid = t.identifier === undefined ? 1 : t.identifier + 1;
        this._session.dispatchPointer(kind, pid, t.clientX - ox, t.clientY - oy, Date.now());
      }
      this._session.pump(Date.now());
    },

    onTouchStart(e) {
      this._dispatchTouches(0, e);
    },
    onTouchMove(e) {
      this._dispatchTouches(1, e);
    },
    onTouchEnd(e) {
      this._dispatchTouches(2, e);
    },
    onTouchCancel(e) {
      this._dispatchTouches(3, e);
    },

    onImeInput(e) {
      if (!this._session) return;
      const d = (e && e.detail) || {};
      const val = d.value || "";
      const cursor = typeof d.cursor === "number" ? d.cursor : val.length;
      this._session.dispatchImeInput(val, cursor, false);
      this._session.requestNextFrame();
    },

    onImeConfirm(e) {
      if (!this._session) return;
      const val = (e && e.detail && e.detail.value) || "";
      this._session.dispatchImeConfirm(0, val, false);
      this._session.requestNextFrame();
    },

    onImeBlur() {
      if (!this._session) return;
      this._session.dispatchImeBlur();
      this._session.requestNextFrame();
    },
  },
});
