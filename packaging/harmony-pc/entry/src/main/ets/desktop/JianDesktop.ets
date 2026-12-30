import { common } from '@kit.AbilityKit'
import { statusBarManager } from '@kit.DeskTopExtensionKit'
import { image } from '@kit.ImageKit'
import { hilog } from '@kit.PerformanceAnalysisKit'
import { BusinessError } from '@kit.BasicServicesKit'
import { desktopActions } from './Actions'

// One per UIAbility. The tray follows the live window. QuickBar entries
// remain available when the application exits, including for cold launches.
export class JianDesktop {
  private disposed: boolean = false
  private installed: boolean = false

  private context: common.UIAbilityContext

  constructor(context: common.UIAbilityContext) { this.context = context }

  start(): void {
    if (canIUse('SystemCapability.PCService.StatusBarManager')) {
      this.registerTray()
    }
    if (canIUse('SystemCapability.PCService.QuickBarManager')) {
      this.registerTasks().catch((error: Error) => {
        hilog.warn(0x0101, 'JianPC', 'Quick bar unavailable (%{public}s)', error.message)
      })
    }
  }

  private async registerTasks(): Promise<void> {
    const tasks = await import('./QuickBar')
    if (!this.disposed) await tasks.syncQuickBar(this.context, desktopActions())
  }

  private async registerTray(): Promise<void> {
    try {
      const resources = this.context.resourceManager
      const data = resources.getMediaContentSync($r('app.media.jian').id)
      const source = image.createImageSource(data.buffer)
      try {
        const icon = await source.createPixelMap({ desiredSize: { width: 48, height: 48 } })
        try {
          if (this.disposed) return
          const show: statusBarManager.StatusBarMenuItem = {
            title: resources.getStringSync($r('app.string.show_window').id),
            menuAction: { abilityName: 'EntryAbility', moduleName: 'entry' }
          }
          const item: statusBarManager.StatusBarItem = {
            icons: { white: icon, black: icon },
            quickOperation: {
              title: resources.getStringSync($r('app.string.app_name').id),
              height: 192, abilityName: 'JianTrayAbility', moduleName: 'entry'
            },
            statusBarGroupMenu: [[show]]
          }
          statusBarManager.addToStatusBar(this.context, item)
          this.installed = true
        } finally {
          await icon.release()
        }
      } finally {
        await source.release()
      }
    } catch (e) {
      hilog.warn(0x0101, 'JianPC', 'Failed to add tray (%{public}d)', (e as BusinessError).code)
    }
  }

  dispose(): void {
    this.disposed = true
    if (!this.installed) return
    this.installed = false
    try {
      statusBarManager.removeFromStatusBar(this.context)
    } catch (e) {
      hilog.warn(0x0101, 'JianPC', 'Could not remove status bar icon (%{public}d)', (e as BusinessError).code)
    }
  }
}
