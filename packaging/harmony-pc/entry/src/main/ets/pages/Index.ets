import { util } from '@kit.ArkTS'
import { picker, fileIo } from '@kit.CoreFileKit'
import { NodeContent } from '@kit.ArkUI'
import { common } from '@kit.AbilityKit'
import { hilog } from '@kit.PerformanceAnalysisKit'
import pc from 'libjian_pc.so'
import { STARTUP_DOCUMENT } from './Launch'
import { EventKind, keyName, modifiers, PcInput } from './PcInput'
import { JianWebView, WebSlot, WebPlacement } from './JianWebView'

@Entry({ useSharedStorage: true })
@Component
struct Index {
  @State problem: ResourceStr = ''
  @LocalStorageLink('route') @Watch('routeChanged') route: string = ''
  @LocalStorageLink('density') @Watch('rescale') density: number = 0
  private widthVp: number = 0
  private heightVp: number = 0
  private content: NodeContent = new NodeContent()
  private attached: boolean = false
  private firstFrame: boolean = false
  @State browsers: WebSlot[] = []
  private nextKey: number = 0
  private timer: number = -1
  private active: boolean = true
  private immediate: boolean = false
  private request: number = 0
  private input: PcInput = new PcInput((kind: EventKind, text: string) => {
    this.event(kind, 0, 0, 0, 0, 0, text)
  })

  private routeChanged(): void {
    if (!this.firstFrame || !this.route) return
    const route = this.route
    this.route = ''
    if (STARTUP_DOCUMENT) return
    const flags = this.event(EventKind.Desktop, 0, 0, 0, 0, 0, route)
    if (flags >= 0 && (flags & 2) !== 0) return
    if (route === 'gallery') this.swap(EventKind.Gallery)
    if (route === 'web') this.swap(EventKind.Web)
    if (route === 'island') this.swap(EventKind.Island)
  }

  private rescale(): void {
    if (this.attached) this.resize(this.widthVp, this.heightVp)
  }

  private resize(width: number, height: number): void {
    this.widthVp = width
    this.heightVp = height
    const ui = this.getUIContext()
    const w = Math.max(0, Math.round(ui.vp2px(width)))
    const h = Math.max(0, Math.round(ui.vp2px(height)))
    if (!this.attached && (!w || !h)) return
    const kind = this.attached ? EventKind.Resize : EventKind.Attach
    this.attached = true
    if (this.event(kind, w, h, ui.vp2px(1)) < 0) {
      if (kind === EventKind.Attach) this.attached = false
      return
    }
    if (kind === EventKind.Attach && STARTUP_DOCUMENT) {
      try {
        const bytes = ui.getHostContext()!.resourceManager.getRawFileContentSync('main.op')
        const source = util.TextDecoder.create('utf-8').decodeToString(bytes)
        this.event(EventKind.Document, 0, 0, 0, 0, 0, source)
      } catch (_) {
        this.problem = $r('app.string.open_error')
      }
    }
  }

  // Only a changed source or a new ID needs a new WebviewController.
  private syncBrowsers(): void {
    const delta = pc.webViews(this.content)
    if (!delta) return
    const placements = JSON.parse(delta) as WebPlacement[]
    const next: WebSlot[] = []
    for (const view of placements) {
      const existing = this.browsers.find((slot: WebSlot) => slot.view.id === view.id)
      if (existing && existing.view.source === view.source && existing.view.remote === view.remote) {
        existing.view = view
        next.push(existing)
      } else {
        next.push(new WebSlot(view, ++this.nextKey))
      }
    }
    this.browsers = next
  }

  private close(): void {
    this.request++
    clearTimeout(this.timer)
    this.immediate = false
    this.timer = -1
    this.input.request(false)
    if (this.attached) pc.dispatch(this.content, EventKind.Destroy, 0, 0, 0, 0, 0, '')
    this.attached = false
    this.firstFrame = false
    this.browsers = []
  }
  aboutToDisappear(): void { this.close() }
  onPageHide(): void {
    this.active = false
    this.immediate = false
    clearTimeout(this.timer)
    this.input.request(false)
    this.event(EventKind.Active)
  }
  onPageShow(): void {
    this.active = true
    this.event(EventKind.Active, 0, 0, 1)
  }

  private schedule(ms: number): void {
    if (ms === 0 && this.immediate) return
    clearTimeout(this.timer)
    if (!this.active || !this.attached) return
    this.immediate = ms === 0
    this.timer = setTimeout(() => {
      this.immediate = false
      this.timer = -1
      const flags = this.event(EventKind.Draw)
      if (flags >= 0) this.syncBrowsers()
      if (flags >= 4) this.schedule(flags >> 2)
      if (flags >= 0 && !this.firstFrame) {
        this.firstFrame = true
        this.routeChanged()
      }
    }, ms)
  }

  private event(kind: EventKind, x: number = 0, y: number = 0, a: number = 0, b: number = 0,
    mods: number = 0, text: string = ''): number {
    if (!this.attached) return -1
    const result = pc.dispatch(this.content, kind, x, y, a, b, mods, text)
    if (result < 0) {
      this.problem = result === -3 ? $r('app.string.invalid_doc') : $r('app.string.surface_error')
      hilog.error(0x0101, 'JianPC', 'Native event %{public}d failed (%{public}d)',kind,result)
      return result
    }
    this.input.request(this.active && (result & 1) !== 0)
    if (kind !== EventKind.Draw) this.schedule(0)
    return result
  }

  private focus(): void {
    try {
      this.getUIContext().getFocusController().requestFocus('jian-surface')
    } catch (_) {
      hilog.warn(0x0101, 'JianPC', 'Focus request failed')
    }
  }

  private async open(): Promise<void> {
    const request = ++this.request
    try {
      const context = this.getUIContext().getHostContext() as common.UIAbilityContext
      const files = await new picker.DocumentViewPicker(context).select({
        maxSelectNumber: 1, fileSuffixFilters: ['Jian|.op,.json']
      })
      if (request !== this.request || files.length === 0) return
      const file = await fileIo.open(files[0], fileIo.OpenMode.READ_ONLY)
      try {
        const stat = await fileIo.stat(file.fd)
        if (stat.size < 1 || stat.size > 16777216) { this.problem = $r('app.string.invalid_doc'); return }
        const buffer = new ArrayBuffer(stat.size)
        const read = await fileIo.read(file.fd, buffer)
        if (request !== this.request) return
        if (read !== stat.size) { this.problem = $r('app.string.invalid_doc'); return }
        const source = util.TextDecoder.create('utf-8').decodeToString(new Uint8Array(buffer))
        if (this.event(EventKind.Document, 0, 0, 0, 0, 0, source) >= 0) {
          this.problem = ''
          this.focus()
        }
      } finally {
        await fileIo.close(file)
      }
    } catch (_) {
      if (request === this.request) this.problem = $r('app.string.open_error')
    }
  }

  private swap(kind: EventKind): void {
    this.request++
    if (this.event(kind) >= 0) this.problem = ''
    this.focus()
  }

  build() {
    Column() {
      if (!STARTUP_DOCUMENT) {
        Row({ space: 8 }) {
          Text('Jian UI').fontWeight(FontWeight.Bold).fontSize(18).fontColor($r('app.color.ink')).maxLines(1).flexShrink(1)
          Blank()
          Button($r('app.string.gallery')).onClick(() => { this.swap(EventKind.Gallery) })
          Button('WebView').onClick(() => { this.swap(EventKind.Web) })
          Button('3D').onClick(() => { this.swap(EventKind.Island) })
          Button($r('app.string.open')).onClick(() => { this.open() })
        }.height(60).width('100%').padding({left:16,right:16})
      }
      if (this.problem !== '') {
        Text(this.problem).fontColor($r('app.color.error')).padding(8)
      }
      Stack({ alignContent: Alignment.TopStart }) {
        Stack() { ContentSlot(this.content) }
          .onSizeChange((_previous: SizeOptions, size: SizeOptions) => {
            this.resize(Number(size.width), Number(size.height))
          })
          .id('jian-surface').width('100%').height('100%').focusable(true).defaultFocus(true)
          .onBlur(() => { this.event(EventKind.Blur) })
          .onMouse((e: MouseEvent) => {
            if (e.action === MouseAction.Press) this.focus()
            const action = e.action === MouseAction.Press ? EventKind.Press :
              e.action === MouseAction.Release ? EventKind.Release : EventKind.Move
            const button = e.button === MouseButton.Right ? 1 : e.button === MouseButton.Middle ? 2 : 0
            this.event(action, e.x, e.y, button, 0, modifiers(e))
          })
          .onTouch((e: TouchEvent) => {
            if (e.source === SourceType.Mouse || e.changedTouches.length === 0) return
            const point = e.changedTouches[0]
            if (e.type === TouchType.Down) this.focus()
            const kind = e.type === TouchType.Down ? EventKind.TouchDown :
              e.type === TouchType.Move ? EventKind.TouchMove :
              e.type === TouchType.Up ? EventKind.TouchUp : EventKind.TouchCancel
            this.event(kind, point.x, point.y)
          })
          .onAxisEvent((e: AxisEvent) => {
            this.event(EventKind.Wheel, e.x, e.y, e.getHorizontalAxisValue(), e.getVerticalAxisValue(), modifiers(e))
          })
          .onKeyEvent((e: KeyEvent): boolean => {
            if (e.type !== KeyType.Down) return false
            const name = keyName(e)
            const mods = modifiers(e)
            if (!STARTUP_DOCUMENT && (mods & 2) !== 0 && name === 'o') {
              this.open()
              return true
            }
            if (this.input.active() && (mods & 6) === 0 && (name.length === 1 || name === 'space' ||
              name === 'enter' || name === 'backspace' || name === 'delete')) return false
            const code = this.event(EventKind.Key, 0, 0, 0, 0, mods, name)
            return code >= 0 && (code & 2) !== 0
          })
        ForEach(this.browsers, (slot: WebSlot) => {
          JianWebView({ slot: slot })
        }, (slot: WebSlot) => slot.key.toString())
      }.width('100%').layoutWeight(1).clip(true)
    }.width('100%').height('100%').backgroundColor($r('app.color.start_bg'))
  }
}
