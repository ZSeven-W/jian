import { common } from '@kit.AbilityKit'
import { hilog } from '@kit.PerformanceAnalysisKit'
import { DesktopAction, desktopActions } from '../desktop/Actions'

@Entry
@Component
struct TrayPanel {
  private actions: DesktopAction[] = desktopActions()

  private async launch(id: string): Promise<void> {
    const context = this.getUIContext().getHostContext() as common.UIExtensionContext
    try {
      await context.startAbility({
        bundleName: context.applicationInfo.name,
        moduleName: 'entry', abilityName: 'EntryAbility', parameters: { jianAction: id }
      })
    } catch (_) {
      hilog.error(0x0101, 'JianPC', 'Could not activate the main window')
    }
  }

  build() {
    Column({ space: 8 }) {
      ForEach(this.actions, (action: DesktopAction) => {
        Button(action.title).width('100%').height(36).onClick(() => { this.launch(action.id) })
      }, (item: DesktopAction) => item.id)
    }.width('100%').padding(12)
  }
}
