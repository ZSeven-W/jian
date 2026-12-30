import inputMethod from '@ohos.inputMethod';
import { hilog } from '@kit.PerformanceAnalysisKit';
import { KeyCode } from '@kit.InputKit';

export enum EventKind {
  Attach = 0, Resize, Move, Press, Release, Wheel, Key, Commit, Preedit, Blur,
  TouchDown, TouchMove, TouchUp, TouchCancel, Gallery, Island, Document, Active, Draw, Destroy, Web, Desktop
}

export function keyName(event: KeyEvent): string {
  switch (event.keyCode) {
    case KeyCode.KEYCODE_DPAD_UP: return 'arrowup'
    case KeyCode.KEYCODE_DPAD_LEFT: return 'arrowleft'
    case KeyCode.KEYCODE_DPAD_RIGHT: return 'arrowright'
    case KeyCode.KEYCODE_DPAD_DOWN: return 'arrowdown'
    case KeyCode.KEYCODE_MOVE_HOME: return 'home'
    case KeyCode.KEYCODE_MOVE_END: return 'end'
    case KeyCode.KEYCODE_ENTER: return 'enter'
    case KeyCode.KEYCODE_ESCAPE: return 'escape'
    case KeyCode.KEYCODE_DEL: return 'backspace'
    case KeyCode.KEYCODE_FORWARD_DEL: return 'delete'
    case KeyCode.KEYCODE_TAB: return 'tab'
    case KeyCode.KEYCODE_SPACE: return 'space'
    case KeyCode.KEYCODE_PAGE_UP: return 'pageup'
    case KeyCode.KEYCODE_PAGE_DOWN: return 'pagedown'
  }
  if (event.keyCode >= KeyCode.KEYCODE_A && event.keyCode <= KeyCode.KEYCODE_Z) {
    return String.fromCharCode(97 + event.keyCode - KeyCode.KEYCODE_A)
  }
  return event.keyText.toLowerCase()
}

export function modifiers(e: KeyEvent | MouseEvent | AxisEvent): number {
  let result = 0
  if (e.getModifierKeyState?.(['Shift'])) result |= 1
  if (e.getModifierKeyState?.(['Ctrl'])) result |= 2
  if (e.getModifierKeyState?.(['Alt'])) result |= 4
  return result
}

// Register exact listener references so one window cannot remove another's callbacks.
export class PcInput {
  private ime: inputMethod.InputMethodController = inputMethod.getController()
  private requested: boolean = false
  private attached: boolean = false
  private pending: boolean = false
  private send: (kind: EventKind, text: string) => void
  constructor(send: (kind: EventKind, text: string) => void) {
    this.send = send
  }
  private insert = (text: string): void => {
    if (this.requested) this.send(EventKind.Commit, text)
  }
  private erase = (count: number, key: string): void => {
    if (!this.requested) return
    for (let i = 0; i < Math.min(count, 4096); ++i) this.send(EventKind.Key, key)
  }
  private backspace = (count: number): void => { this.erase(count, 'backspace') }
  private del = (count: number): void => { this.erase(count, 'delete') }
  private enter = (): void => { if (this.requested) this.send(EventKind.Key, 'enter') }
  private preview = (text: string, _range: inputMethod.Range): void => {
    if (this.requested) this.send(EventKind.Preedit, text)
  }
  private endPreview = (): void => { if (this.requested) this.send(EventKind.Preedit, '') }

  active(): boolean { return this.attached && this.requested }

  request(enable: boolean): void {
    if (this.requested === enable) return
    this.requested = enable
    this.sync()
  }

  private async sync(): Promise<void> {
    if (this.pending) return
    this.pending = true
    try {
      while (this.requested !== this.attached) {
        if (this.requested) {
          await this.ime.attach(true, {
            inputAttribute: {
              textInputType: inputMethod.TextInputType.TEXT,
              enterKeyType: inputMethod.EnterKeyType.UNSPECIFIED
            }
          })
          this.attached = true
          this.ime.on('insertText', this.insert)
          this.ime.on('deleteLeft', this.backspace)
          this.ime.on('deleteRight', this.del)
          this.ime.on('sendFunctionKey', this.enter)
          this.ime.on('setPreviewText', this.preview)
          this.ime.on('finishTextPreview', this.endPreview)
        } else {
          this.ime.off('insertText', this.insert)
          this.ime.off('deleteLeft', this.backspace)
          this.ime.off('deleteRight', this.del)
          this.ime.off('sendFunctionKey', this.enter)
          this.ime.off('setPreviewText', this.preview)
          this.ime.off('finishTextPreview', this.endPreview)
          this.attached = false
          await this.ime.detach()
        }
      }
    } catch (_) {
      hilog.warn(0x0101, 'JianPC', 'Input method service unavailable')
    } finally {
      this.pending = false
    }
  }
}
