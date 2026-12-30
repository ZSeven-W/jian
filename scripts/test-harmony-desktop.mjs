// Run the shipped ArkTS service adapters against in-memory PC service doubles.
// Node 22.15+ strips type annotations. DevEco still checks the actual SDK ABI.
import { strict as assert } from 'node:assert'
import { readFileSync } from 'node:fs'
import { registerHooks, stripTypeScriptTypes } from 'node:module'
import { test } from 'node:test'

const ets = new URL('../packaging/harmony-pc/entry/src/main/ets/', import.meta.url)
const sdk = { deviceInfo: { sdkApiVersion: 22 }, statusBarManager: {}, quickBarManager: {}, image: {} }
globalThis.jianMock = sdk
globalThis.$r = id => ({ id })
globalThis.canIUse = name => name.endsWith('StatusBarManager')
registerHooks({
  resolve(name, context, next) {
    if (name.startsWith('@kit.')) return { url: 'mock:sdk', shortCircuit: true }
    if (context.parentURL?.startsWith(ets.href) && name.startsWith('.')) {
      const url = new URL(name + '.ets', context.parentURL)
      url.search = new URL(context.parentURL).search
      return { url: url.href, shortCircuit: true }
    }
    return next(name, context)
  },
  load(url, context, next) {
    if (url === 'mock:sdk') {
      return { format: 'module', shortCircuit: true, source: `
        export const { deviceInfo, statusBarManager, quickBarManager, image } = globalThis.jianMock
        export const Want = {}, BusinessError = {}, common = {}, hilog = { warn: console.warn }
      ` }
    }
    if (!url.startsWith(ets.href)) return next(url, context)
    const source = url.endsWith('/Launch.ets?packed')
      ? 'export const STARTUP_DOCUMENT = true'
      : stripTypeScriptTypes(readFileSync(new URL(url), 'utf8'))
    return { format: 'module', shortCircuit: true, source }
  }
})

const { desktopActions, launchAction } = await import(new URL('desktop/Actions.ets', ets))
const { syncQuickBar } = await import(new URL('desktop/QuickBar.ets', ets))
const { JianDesktop } = await import(new URL('desktop/JianDesktop.ets', ets))
const context = { resourceManager: { getStringSync: key => key, getMediaContentSync: () => new Uint8Array(4) } }

test('cold and warm launches accept only this application’s registered commands', async () => {
  const packed = await import(new URL('desktop/Actions.ets?packed', ets))
  for (const { id } of desktopActions()) {
    const want = { parameters: { jianAction: id } }
    assert.equal(launchAction(want), id)
    assert.equal(packed.launchAction(want), '')
  }
  assert.equal(packed.launchAction({ parameters: { jianAction: 'show' } }), 'show')
  assert.equal(launchAction({ parameters: { jianAction: 'file:///private' } }), '')
  assert.equal(launchAction({}), '')
})

test('quick bar respects the API floor and reconciles without disturbing foreign entries', async () => {
  const groups = []
  let tasks = []
  let changes = 0
  Object.assign(sdk.quickBarManager, {
    getCustomCategories: () => groups,
    addCustomCategory: (_, categoryName) => {
      const group = { categoryId: 1, categoryName }
      groups.push(group)
      return group
    },
    getTasksFromCategory: () => structuredClone(tasks),
    addQuickTask: (_, categoryId, taskInfo) => tasks.push({ taskId: ++changes, categoryId, taskInfo }),
    updateQuickTask: (_, updated) => {
      changes++
      tasks = tasks.map(task => task.taskId === updated.taskId ? updated : task)
    },
    deleteQuickTask: (_, id) => { changes++; tasks = tasks.filter(t => t.taskId !== id) }
  })
  sdk.deviceInfo.sdkApiVersion = 18
  await syncQuickBar(context, desktopActions())
  assert.equal(groups.length, 0)
  sdk.deviceInfo.sdkApiVersion = 22
  await syncQuickBar(context, desktopActions())
  const count = changes
  assert.equal(count, desktopActions().length)
  tasks.push({ taskId: 100, taskInfo: { abilityName: 'Other' } })
  await syncQuickBar(context, desktopActions())
  assert.equal(changes, count)
  assert.equal(groups.length, 1)
  await syncQuickBar(context, [{ id: 'gallery', title: 'Updated' }])
  assert.deepEqual(tasks.map(t => t.taskId), [1, 100])
  assert.equal(tasks[0].taskInfo.taskName, 'Updated')
  assert.equal(launchAction({ parameters: { jianAction: tasks[0].taskInfo.parameters[0].value } }), 'gallery')
})

test('tray teardown is idempotent and closing during icon decode cannot leak a tray item', async () => {
  let installed = 0
  let removed = 0
  let released = 0
  let tray
  sdk.image.createImageSource = () => ({
    createPixelMap: async () => ({ release: () => { released++ } }),
    release: () => { released++ }
  })
  sdk.statusBarManager.addToStatusBar = (_, item) => { installed++; tray = item }
  sdk.statusBarManager.removeFromStatusBar = () => { removed++ }
  const early = new JianDesktop(context)
  early.start()
  early.dispose()
  await new Promise(resolve => setImmediate(resolve))
  assert.equal(installed, 0)
  const app = new JianDesktop(context)
  app.start()
  await new Promise(resolve => setImmediate(resolve))
  assert.equal(installed, 1)
  assert.equal(tray.quickOperation.abilityName, 'JianTrayAbility')
  assert.equal(tray.statusBarGroupMenu[0][0].menuAction.abilityName, 'EntryAbility')
  app.dispose()
  app.dispose()
  assert.equal(removed, 1)
  assert.equal(released, 4)
})
