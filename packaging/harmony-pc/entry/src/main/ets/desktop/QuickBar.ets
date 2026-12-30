import { deviceInfo, BusinessError } from '@kit.BasicServicesKit'
import { quickBarManager } from '@kit.DeskTopExtensionKit'
import { common } from '@kit.AbilityKit'
import { ACTION_KEY } from './Actions'
import type { DesktopAction } from './Actions'

function actionId(task: quickBarManager.QuickTask): string {
  if (deviceInfo.sdkApiVersion >= 22) {
    if (task.taskInfo.abilityName !== 'EntryAbility') return ''
    const param = task.taskInfo.parameters?.find((p: quickBarManager.ParameterItem) => p.key === ACTION_KEY)
    return param?.value ?? ''
  }
  return ''
}

// QuickBar data survives an app restart. Reconcile this application's own
// tagged tasks, preserving unrelated menus, categories and task IDs.
export async function syncQuickBar(context: common.UIAbilityContext, actions: DesktopAction[]): Promise<void> {
  if (deviceInfo.sdkApiVersion >= 22) {
    try {
      let groups: quickBarManager.CustomCategory[] = []
      try {
        groups = await quickBarManager.getCustomCategories(context)
      } catch (e) {
        if ((e as BusinessError).code !== 1020210003) throw new Error((e as BusinessError).message)
      }
      const categoryName = 'Jian UI'
      const group = groups.find((g: quickBarManager.CustomCategory) => g.categoryName === categoryName)
      const category = group ?? await quickBarManager.addCustomCategory(context, categoryName)
      let tasks: quickBarManager.QuickTask[] = []
      if (group) {
        try {
          tasks = await quickBarManager.getTasksFromCategory(context, category.categoryId)
        } catch (e) {
          if ((e as BusinessError).code !== 1020210004) throw new Error((e as BusinessError).message)
        }
      }
      for (const action of actions) {
        const title = typeof action.title === 'string' ? action.title :
          context.resourceManager.getStringSync(action.title.id)
        const info: quickBarManager.QuickTaskInfo = {
          taskName: title, abilityName: 'EntryAbility', moduleName: 'entry',
          parameters: [{ key: ACTION_KEY, value: action.id }]
        }
        const index = tasks.findIndex((t: quickBarManager.QuickTask) => actionId(t) === action.id)
        if (index === -1) {
          await quickBarManager.addQuickTask(context, category.categoryId, info)
        } else {
          const match = tasks.splice(index, 1)[0]
          if (match.taskInfo.taskName !== title) {
            match.taskInfo = info
            await quickBarManager.updateQuickTask(context, match)
          }
        }
      }
      for (const stale of tasks) {
        if (actionId(stale)) await quickBarManager.deleteQuickTask(context, stale.taskId)
      }
    } catch (e) {
      throw new Error('QuickBar: ' + (e as Error).message)
    }
  }
}
