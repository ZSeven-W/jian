import { Want } from '@kit.AbilityKit'
import { STARTUP_DOCUMENT } from '../pages/Launch'

export const ACTION_KEY: string = 'jianAction'

export interface DesktopAction {
  id: string
  title: ResourceStr
}

// Shared by the tray popover and persistent quick bar menu. A packaged
// document must never be replaced by the host's demo views via a Want.
export function desktopActions(): DesktopAction[] {
  if (STARTUP_DOCUMENT) return [{ id: 'show', title: $r('app.string.show_window') }]
  return [
    { id: 'gallery', title: $r('app.string.gallery') },
    { id: 'web', title: 'WebView' },
    { id: 'island', title: '3D' }
  ]
}

export function launchAction(want: Want): string {
  const id = want.parameters?.[ACTION_KEY]
  if (typeof id !== 'string') return ''
  return desktopActions().some((item: DesktopAction) => item.id === id) ? id : ''
}
