import { WeChatGlobalApi, WeChatHostRequest } from "./protocol";

export type DeliverHostResponseFn = (reqId: number, ok: boolean, payloadJson: string) => void;

function errMessage(err: unknown): string {
  if (err && typeof err === "object" && "errMsg" in err) {
    return String((err as { errMsg?: unknown }).errMsg || "wechat api failed");
  }
  return err instanceof Error ? err.message : String(err);
}

/**
 * Execute queued host requests emitted by `WeChatRuntimeHost` against `wx.*` Mini Program APIs.
 */
export function dispatchWeChatHostRequests(
  wxApi: WeChatGlobalApi | undefined,
  requests: WeChatHostRequest[],
  deliverResponse: DeliverHostResponseFn
): void {
  if (!wxApi || requests.length === 0) {
    return;
  }

  for (let i = 0; i < requests.length; i += 1) {
    const req = requests[i];
    switch (req.type) {
      case "networkRequest":
        if (typeof wxApi.request === "function") {
          wxApi.request({
            url: req.url,
            method: req.method,
            header: req.headers,
            data: req.body,
            timeout: req.timeoutMs || undefined,
            success(res) {
              deliverResponse(
                req.id,
                true,
                JSON.stringify({
                  status: res.statusCode,
                  headers: res.header || {},
                  body: res.data,
                })
              );
            },
            fail(err) {
              deliverResponse(req.id, false, errMessage(err));
            },
          });
        } else {
          deliverResponse(req.id, false, "wx.request unavailable");
        }
        break;

      case "storageGet":
        if (typeof wxApi.getStorage === "function") {
          wxApi.getStorage({
            key: req.key,
            success(res) {
              deliverResponse(req.id, true, JSON.stringify(res.data === undefined ? null : res.data));
            },
            fail() {
              deliverResponse(req.id, true, "null");
            },
          });
        } else {
          deliverResponse(req.id, true, "null");
        }
        break;

      case "storageSet":
        if (typeof wxApi.setStorage === "function") {
          wxApi.setStorage({
            key: req.key,
            data: req.value,
            success() {
              deliverResponse(req.id, true, "null");
            },
            fail(err) {
              deliverResponse(req.id, false, errMessage(err));
            },
          });
        } else {
          deliverResponse(req.id, false, "wx.setStorage unavailable");
        }
        break;

      case "storageDelete":
        if (typeof wxApi.removeStorage === "function") {
          wxApi.removeStorage({
            key: req.key,
            success() {
              deliverResponse(req.id, true, "null");
            },
            fail(err) {
              deliverResponse(req.id, false, errMessage(err));
            },
          });
        } else {
          deliverResponse(req.id, false, "wx.removeStorage unavailable");
        }
        break;

      case "storageClear":
        if (typeof wxApi.clearStorage === "function") {
          wxApi.clearStorage({
            success() {
              deliverResponse(req.id, true, "null");
            },
            fail(err) {
              deliverResponse(req.id, false, errMessage(err));
            },
          });
        } else {
          deliverResponse(req.id, false, "wx.clearStorage unavailable");
        }
        break;

      case "storageKeys":
        if (typeof wxApi.getStorageInfo === "function") {
          wxApi.getStorageInfo({
            success(res) {
              deliverResponse(req.id, true, JSON.stringify(res.keys || []));
            },
            fail(err) {
              deliverResponse(req.id, false, errMessage(err));
            },
          });
        } else {
          deliverResponse(req.id, true, "[]");
        }
        break;

      case "clipboardRead":
        if (typeof wxApi.getClipboardData === "function") {
          wxApi.getClipboardData({
            success(res) {
              deliverResponse(req.id, true, res.data || "");
            },
            fail(err) {
              deliverResponse(req.id, false, errMessage(err));
            },
          });
        } else {
          deliverResponse(req.id, false, "wx.getClipboardData unavailable");
        }
        break;

      case "clipboardWrite":
        if (typeof wxApi.setClipboardData === "function") {
          wxApi.setClipboardData({
            data: req.text,
            success() {
              deliverResponse(req.id, true, "null");
            },
            fail(err) {
              deliverResponse(req.id, false, errMessage(err));
            },
          });
        } else {
          deliverResponse(req.id, false, "wx.setClipboardData unavailable");
        }
        break;

      case "toast":
        if (typeof wxApi.showToast === "function") {
          wxApi.showToast({
            title: req.message,
            icon: req.level === "success" ? "success" : req.level === "error" ? "error" : "none",
            duration: req.durationMs || 2000,
          });
        }
        break;

      case "alert":
        if (typeof wxApi.showModal === "function") {
          wxApi.showModal({
            title: req.title,
            content: req.message,
            showCancel: false,
          });
        }
        break;

      case "confirm":
        if (typeof wxApi.showModal === "function") {
          wxApi.showModal({
            title: req.title,
            content: req.message,
            showCancel: true,
            success(res) {
              deliverResponse(req.id, true, res.confirm ? "true" : "false");
            },
            fail() {
              deliverResponse(req.id, true, "false");
            },
          });
        } else {
          deliverResponse(req.id, true, "false");
        }
        break;

      case "navigate":
        if (req.action === "back" && typeof wxApi.navigateBack === "function") {
          wxApi.navigateBack({ delta: 1 });
        } else if (req.action === "replace" && typeof wxApi.redirectTo === "function") {
          wxApi.redirectTo({ url: req.path });
        } else if (typeof wxApi.navigateTo === "function") {
          wxApi.navigateTo({ url: req.path });
        }
        break;

      case "openUrl":
        if (typeof wxApi.setClipboardData === "function") {
          wxApi.setClipboardData({ data: req.url });
        }
        break;

      case "imageFetch":
        deliverResponse(req.id, false, "remote image binary resolve via canvas.createImage");
        break;

      case "imeControl":
        // Managed synchronously by the component overlay binding.
        break;
    }
  }
}
