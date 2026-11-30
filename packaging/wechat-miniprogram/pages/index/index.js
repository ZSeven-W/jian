const DEMO_OP = require("./demo.op");

Page({
  data: {
    opDoc: DEMO_OP,
  },

  onJianReady(e) {
    console.log("[jian-wechat] ready", e.detail);
  },

  onJianError(e) {
    console.error("[jian-wechat] error", e.detail);
    if (typeof wx.showToast === "function") {
      wx.showToast({
        title: (e.detail && e.detail.message) || "Render failed",
        icon: "none",
      });
    }
  },
});
