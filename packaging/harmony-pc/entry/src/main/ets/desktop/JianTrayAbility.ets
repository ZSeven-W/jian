import { hilog } from '@kit.PerformanceAnalysisKit'
import { StatusBarViewExtensionAbility } from '@kit.DeskTopExtensionKit'
import { UIExtensionContentSession, Want } from '@kit.AbilityKit'

export default class JianTrayAbility extends StatusBarViewExtensionAbility {
  onSessionCreate(_want: Want, session: UIExtensionContentSession): void {
    try {
      session.loadContent('pages/TrayPanel')
    } catch (_) {
      hilog.error(0x0101, 'JianPC', 'Could not open tray panel')
    }
  }
}
