import { UIAbility, Want } from '@kit.AbilityKit'
import { window } from '@kit.ArkUI'
import { hilog } from '@kit.PerformanceAnalysisKit'
import { JianDesktop } from '../desktop/JianDesktop'
import { launchAction } from '../desktop/Actions'

export default class EntryAbility extends UIAbility {
  private desktop?: JianDesktop
  private storage: LocalStorage = new LocalStorage()
  private main?: window.Window
  private densityChanged = (density: number): void => {
    this.storage.set('density', density)
  }

  onCreate(want: Want): void {
    this.storage.setOrCreate('route', launchAction(want))
    this.storage.setOrCreate('density', 0)
  }
  onNewWant(want: Want): void { this.storage.set('route', launchAction(want)) }

  onWindowStageCreate(stage: window.WindowStage): void {
    try {
      this.main = stage.getMainWindowSync()
      this.main.on('systemDensityChange', this.densityChanged)
    } catch (_) {
      hilog.warn(0x0101, 'JianPC', 'Density listener unavailable')
    }
    this.desktop = new JianDesktop(this.context)
    this.desktop.start()
    stage.loadContent('pages/Index', this.storage, error => {
      if (error.code) {
        hilog.error(0x0101, 'JianPC', 'Window initialization failed (%{public}d)', error.code)
      }
    })
  }

  onWindowStageDestroy(): void {
    this.desktop?.dispose()
    this.desktop = undefined
    try {
      this.main?.off('systemDensityChange', this.densityChanged)
    } catch (_) {
      hilog.warn(0x0101, 'JianPC', 'Window already closed')
    }
    this.main = undefined
  }
}
