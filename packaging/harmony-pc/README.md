# Jian UI · 鸿蒙 PC 原生宿主

面向 HarmonyOS PC 的 ARM64 Stage 工程，最低 API 18，使用 DevEco Studio 6.1.1 和 API 24 验证。应用声明 PC/2in1 设备，支持浮窗、分屏和全屏。ArkTS 管理窗口、文件选择和输入法。N-API 根据 XComponent 的 surface ID 获取原生窗口，Rust 负责布局、命中测试、状态和 wgpu EGL/GLES 渲染。应用不依赖 WebView、JavaScript 画布或 WASM。

## 从源码打包

从仓库根目录运行。默认 DevEco 路径为 macOS 的 `/Applications/DevEco-Studio.app/Contents`。自定义安装可设置 `DEVECO_HOME`、`DEVECO_SDK_HOME` 和 `OHOS_NDK_HOME`。需要 Rust stable、ohpm、hvigorw、Python 3 和 SDK 的 llvm 工具。

```sh
rustup target add aarch64-unknown-linux-ohos
scripts/build-harmony-pc.sh
```

默认生成 `packaging/harmony-pc/entry/build/default/outputs/default/entry-default-unsigned.hap`。脚本会解包检查 PC 设备类型、窗口模式、ArkTS 字节码、两个 ARM64 共享库及其动态链接关系。只准备库和图标时使用 `scripts/build-harmony-pc.sh --native-only`。重新构建 Rust 后再用 DevEco 运行。

打开此目录可配置自己的调试签名，并在 PC 模拟器或设备上运行。不要提交私钥、证书、签名配置或本机 SDK 路径。未签名 HAP 不是可直接安装的商店版本。

## 把一个 .op 文档导出为独立 PC 工程

使用包含此目标的源码版 CLI。准备好原生库后执行以下命令，输出目录必须是新的。

```sh
cargo run --locked -p jian -- check packaging/harmony-pc/examples/counter.op
cargo run --locked -p jian -- pack packaging/harmony-pc/examples/counter.op target/counter-pc --target harmony-pc
```

生成的工程包含两个原生库和 `resources/rawfile/main.op`，启动时直接显示文档。可用 `--appid dev.example.counter` 指定包名。CLI 默认从当前目录下的 `packaging/harmony-pc` 读取宿主，其他位置可用 `--harmony-host` 指定已准备的可信模板。导出过程不会继承签名配置。支持 16 MiB 以内的自包含 UTF-8 文档。外部资源、网络、系统剪贴板和持久化存储需另接平台服务。

## 验收

- 从默认宿主切换到组件库和 3D 页面。用鼠标点击、触控滚动、Tab、Shift-Tab 和中文预编辑，确认没有重复输入。
- 用 Ctrl+O 或“打开 .op”选择文档。加载失败应保持原画面。切换分屏、浮窗和系统缩放，检查点击与图形位置一致。
- 检查最小化、恢复和窗口销毁。每个 surface 由一个 Rust 实例处理，退出时先释放渲染器再销毁原生窗口。
- 在宿主侧运行 `cargo test --locked -p jian-host-ohos --features pc-shell`。在带有测试工具的环境运行 `jian-ui-test run packaging/harmony-pc/examples/counter.json --op packaging/harmony-pc/examples/counter.op`。这些检查验证逻辑和输入契约，仍需设备验证驱动、输入法及生命周期。

[华为设备类型说明](https://developer.huawei.com/consumer/cn/doc/harmonyos-guides/module-configuration-file/) · [XComponent 原生开发指南](https://developer.huawei.com/consumer/en/doc/harmonyos-guides/napi-xcomponent-guidelines/)
