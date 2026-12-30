# Jian UI · 鸿蒙 PC 原生宿主

面向 HarmonyOS PC 的 ARM64 Stage 工程，最低 API 18，使用 DevEco Studio 6.1.1 和 API 24 验证。应用声明 PC/2in1 设备，支持浮窗、分屏和全屏。ArkTS 负责窗口生命周期、文件选择和输入法。Rust 负责布局、命中测试、状态和 wgpu 渲染。

## 原生绘制

默认工程跳过 XComponent。ArkUI 的 `ContentSlot` 挂载一个 NDK 自绘节点，C 端通过 `OH_ArkUI_DrawContext_GetCanvas` 获取系统画布，调用 `OH_Drawing_CanvasDrawBitmap` 提交预乘 RGBA 位图。静态重绘复用最近一帧。页面变化时需要 GPU 读回和位图复制，像素始终留在原生侧。窗口尺寸以物理像素传入，输入坐标和网页布局使用逻辑 vp。

该路径保留 ArkUI 的 Stage 容器。已有 `OHNativeWindow` 的嵌入方可以用 [PcWindow::from_native_window](../../crates/jian-host-ohos/README.md) 直接提交 EGL/GLES 交换链。普通窗口的 `windowId` 不能当作生产者的 `surfaceId` 传入。

## WebView、系统托盘与任务栏

- 在 Rust 视图中使用 `web_view("help", WebContent::Html("<h1>帮助</h1>".into())).h(240.)`。每个窗口内的 ID 需唯一。Jian 计算位置和矩形裁剪，系统 ArkWeb 负责输入和网页显示。调整大小会保留控制器，替换内容或卸载会移除旧视图。网页位于 GPU 画布上方。需要覆盖网页的 Rust 弹窗应先隐藏网页。
- 模板默认仅显示本地 HTML，禁用脚本、文件访问和网络。自建应用若需 `WebContent::Https`，需在 `JianWebView.ets` 开启 `ALLOW_HTTPS` 并在 `module.json5` 声明 `ohos.permission.INTERNET`。只传入应用信任的页面。无头测试可检查 `Window::web_views()` 的几何信息，无法检查网页 DOM。
- 托盘使用系统 `statusBarManager`。左键打开 `JianTrayAbility` 面板，右键菜单可唤起主窗口。主窗口销毁时移除图标。应用未申请后台常驻权限。
- 任务栏使用 `quickBarManager` 的右键快捷任务。系统需支持 QuickBar 且 API 至少为 22。安装后的快捷项可用于冷启动。再次启动会按命令 ID 更新任务并移除过期项，保留其他服务的条目。系统不支持这些扩展时仍可使用主窗口。
- 在 [Actions.ets](entry/src/main/ets/desktop/Actions.ets) 注册命令 ID 和标题，托盘面板和快捷任务共用此列表。主窗口收到匹配的启动参数后，等 Rust 首帧注册处理器，再分发 `DesktopCommand`。在根视图上使用 [on_action 示例](../../crates/jian-ui/README.md#native-browser-and-desktop-commands)。应用应自行确认敏感操作，外部 Want 也可以携带参数。导出的单文档默认只允许“显示窗口”。
- WebView 和菜单命令属于 Rust 视图和 PC 宿主接口。普通 .op 文件无法自行创建浏览器、安装托盘或改变系统任务。

## 使用发行版中的工程

从同一版本的 GitHub Release 下载桌面命令行工具和 `jian-0.5.0-harmony-pc-arm64-deveco.zip`。解压后可用 DevEco Studio 打开 `Jian-PC`，配置自己的签名。无需重编 Rust 即可导出独立应用。

```sh
jian pack Jian-PC/examples/counter.op counter-pc --target harmony-pc --harmony-host Jian-PC
```

## 从源码打包

从仓库根目录运行。默认 DevEco 路径为 macOS 的 `/Applications/DevEco-Studio.app/Contents`。自定义安装可设置 `DEVECO_HOME`、`DEVECO_SDK_HOME` 和 `OHOS_NDK_HOME`。需要 Rust stable、ohpm、hvigorw、Python 3 和 SDK 的 llvm 工具。

```sh
rustup target add aarch64-unknown-linux-ohos
scripts/build-harmony-pc.sh
```

默认生成 `packaging/harmony-pc/entry/build/default/outputs/default/entry-default-unsigned.hap`。脚本会解包检查 PC 设备类型、窗口模式、ArkTS 字节码、两个 ARM64 共享库及其动态链接关系。只准备库和图标时使用 `scripts/build-harmony-pc.sh --native-only`。重新构建 Rust 后再用 DevEco 运行。

打开此目录可配置自己的调试签名，并在 PC 模拟器或设备上运行。不要提交私钥、证书、签名配置或本机 SDK 路径。未签名 HAP 不是可直接安装的商店版本。

## 把一个 .op 文档导出为独立 PC 工程

在仓库中准备好原生库后执行以下命令，输出目录必须是新的。

```sh
cargo run --locked -p jian -- check packaging/harmony-pc/examples/counter.op
cargo run --locked -p jian -- pack packaging/harmony-pc/examples/counter.op target/counter-pc --target harmony-pc
```

生成的工程包含两个原生库和 `resources/rawfile/main.op`，启动时直接显示文档。可用 `--appid dev.example.counter` 指定包名。CLI 默认从当前目录下的 `packaging/harmony-pc` 读取宿主，其他位置可用 `--harmony-host` 指定已准备的可信模板。导出过程不会继承签名配置。支持 16 MiB 以内的自包含 UTF-8 文档。外部资源、网络、系统剪贴板和持久化存储需另接平台服务。

## 验收

- 从默认宿主切换到组件库和 3D 页面。用鼠标点击、触控滚动、Tab、Shift-Tab 和中文预编辑，确认没有重复输入。
- 用 Ctrl+O 或“打开 .op”选择文档。加载失败应保持原画面。切换分屏、浮窗和系统缩放，检查点击与图形位置一致。
- 检查最小化、恢复和窗口销毁。每个自绘节点关联独立的 Rust 实例，退出时先注销绘制回调再释放位图和渲染器。
- 在 WebView 页面输入文字，缩放窗口后检查文字仍在，切换到 3D 后检查网页已卸载。点击状态栏图标和右键菜单，重启应用检查任务栏没有重复项，退出后再通过快捷任务启动。
- 用 Node 22.15 或更高版本运行 `node --test scripts/test-harmony-desktop.mjs`。该测试使用系统服务替身。用 `cargo test --locked -p jian-host-ohos --test desktop bitmap_transfer_cost -- --ignored --nocapture` 在本机测试 1080p 读回和复制耗时。
- 在宿主侧运行 `cargo test --locked -p jian-host-ohos --features pc-shell`。在带有测试工具的环境运行 `jian-ui-test run packaging/harmony-pc/examples/counter.json --op packaging/harmony-pc/examples/counter.op`。这些检查验证逻辑和输入契约，仍需设备验证驱动、输入法及生命周期。

[华为设备类型说明](https://developer.huawei.com/consumer/cn/doc/harmonyos-guides/module-configuration-file/) · [状态栏接入](https://developer.huawei.com/consumer/cn/doc/harmonyos-guides/statusbar-extension-guide/) · [任务栏快捷任务](https://developer.huawei.com/consumer/cn/doc/harmonyos-references/desktop-quickbar-extension-manager/) · [ArkWeb 事件](https://developer.huawei.com/consumer/cn/doc/harmonyos-references/arkts-basic-components-web-events/)
