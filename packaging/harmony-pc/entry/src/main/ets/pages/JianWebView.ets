import { webview } from '@kit.ArkWeb'
import { hilog } from '@kit.PerformanceAnalysisKit'

// This host has no INTERNET permission. Enable this switch and declare
// ohos.permission.INTERNET together in an app that needs HTTPS content.
const ALLOW_HTTPS: boolean = false

export interface WebPlacement {
  id: string
  source: string
  remote: boolean
  x: number
  y: number
  w: number
  h: number
  left: number
  top: number
  width: number
  height: number
}

@Observed
export class WebSlot {
  view: WebPlacement
  key: number
  constructor(view: WebPlacement, key: number) {
    this.view = view
    this.key = key
  }
}

export function allowedPage(url: string): boolean {
  return ALLOW_HTTPS && /^https:\/\/[^/?#\s@\\]+([/?#]|$)/i.test(url)
}

@Component
export struct JianWebView {
  @ObjectLink slot: WebSlot
  private controller: webview.WebviewController = new webview.WebviewController()
  @State failed: boolean = false

  private load(): void {
    const view = this.slot.view
    try {
      if (!view.remote) {
        this.controller.loadData(view.source, 'text/html', 'UTF-8')
      } else if (allowedPage(view.source)) {
        this.controller.loadUrl(view.source)
      } else {
        this.failed = true
      }
    } catch (_) {
      this.failed = true
      hilog.error(0x0101, 'JianPC', 'ArkWeb could not load this view')
    }
  }

  build() {
    Stack({ alignContent: Alignment.TopStart }) {
      if (this.failed) {
        Text($r('app.string.web_error')).padding(12)
      } else {
        Web({ src: 'about:blank', controller: this.controller })
          .width(this.slot.view.w).height(this.slot.view.h)
          .position({ x: this.slot.view.x, y: this.slot.view.y })
          .javaScriptAccess(false).fileAccess(false).domStorageAccess(false)
          .blockNetwork(!this.slot.view.remote || !ALLOW_HTTPS)
          .onLoadIntercept(event => {
            const url = event.data.getRequestUrl()
            if (url === 'about:blank') return false
            return this.slot.view.remote ? !allowedPage(url) : !url.startsWith('data:text/html')
          })
          .onControllerAttached(() => { this.load() })
      }
    }.width(this.slot.view.width).height(this.slot.view.height)
    .position({ x: this.slot.view.left, y: this.slot.view.top }).clip(true)
  }
}
