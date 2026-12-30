---
name: jian-ui-app
description: 使用 Jian UI 与 Jian Kit 设计、搭建和调试原生 Rust 应用，复用组件市场、主题令牌、实体与交互测试。Use for native Jian UI apps, component starters and design systems.
---

# Jian UI 应用开发

识别项目的 Rust 工作区与目标平台。已有应用先阅读根视图、状态实体和主题入口，保留它们的版本与构建方式。只需要 .op 文档时，沿用声明式文档和 `jian check`。

## 从空项目起步

1. 用 `jian-ui-test --version` 检查工具。0.4 起提供组件目录和工程生成。源码仓库中可用 `cargo run --locked -p jian-ui-test --` 代替命令名。
2. 运行 `jian-ui-test market` 查找组件，或用 `jian-ui-test market --html components.html` 生成可搜索的本地目录。自定义目录使用 `--catalog catalog.json`，只读声明式数据。
3. 按目标屏幕选择密度和主题。例如 `jian-ui-test tokens --theme dark --density touch --out tokens.json`。在新的目录创建工程，例如 `jian-ui-test new counter my-panel --tokens tokens.json`。在 Jian 源码根目录开发尚未发布的接口时加 `--local .`。
4. 在工程内运行 `cargo test`，验证真实根视图后再扩展功能。桌面应用用 `cargo run`。无显示环境可用测试验证，注明未进行的真机检查。

## 视图与状态

- 页面使用 `Render` 和持久的 `Entity<T>`，一次性小部件使用 `RenderOnce`。输入框状态和焦点句柄在构造时分配，保持跨帧稳定。更新实体后调用 `cx.notify()`，跨实体重入用 `cx.defer`。
- 组件使用稳定 ID、可访问名称和角色。列表 ID 跟随业务数据。相同名称的按钮放在有独立 ID 的容器中，测试用 `within` 区分。
- 用 `jian_kit::tokens::apply` 加载令牌。优先使用主题的颜色、间距、字号和控件高度。窄屏切换成单栏，并让长内容可滚动。触控场景检查可达性和最小尺寸。
- 只有确认所有视觉依赖都进入版本号时，才对边界内独立内容使用 `cache_paint`。输入态、动画、背景模糊和跨边界阴影通常不适合静态缓存。用 `set_incremental_layout(true)` 和实际负载的性能报告验证收益。

## 鸿蒙 PC

针对 PC/2in1 应用，检查当前源码是否包含 `jian-host-ohos`。原生 Rust 视图可挂载到 `PcWindow`，自包含 .op 文档可先执行 `scripts/build-harmony-pc.sh --native-only`，再用 `jian pack app.op 新目录 --target harmony-pc`。参见 `packaging/harmony-pc/README.md`。区分主机回放、ARM64 链接、DevEco 打包、签名与设备实测。

## 交付检查

保留生成的 `interaction.json` 并为用户主流程补充精确断言。验证键盘、中文输入、焦点恢复、禁用态和窄窗口。自有视图在应用测试中挂载，Gallery 只验证示例。需要实时调试时在开发入口使用 `Session::from_context`，不要把测试服务引入发布应用。说明通过与失败的命令、平台、截图和已知限制。
