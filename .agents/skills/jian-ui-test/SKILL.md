---
name: jian-ui-test
description: 为 Jian UI 原生 Rust 视图编写和运行无头交互测试，复现点击遮挡、焦点、中文输入、响应式布局和可访问性回归。Use for Jian UI headless tests and Gallery scenario replay. For standalone .op documents, distinguish runtime checks from native-view tests.
---

# Jian UI 无头测试

先确认要测的根视图和成功条件。用测试数据挂载真实组件，替换会访问网络、系统剪贴板或用户文件的外部服务。无头模式本身不隔离应用的副作用。

## 选择入口

- 在 Jian 源码根目录检查 `crates/jian-ui-test/Cargo.toml`。存在时运行 `cargo test --locked -p jian-ui-test --test scenarios` 和 `cargo test --locked -p jian-ui --test headless_targets`。
- 运行 Gallery 示例可从 `crates/jian-ui-test/scenarios/forms.json` 开始。用 `cargo run --locked --quiet -p jian-ui-test --example gallery -- crates/jian-ui-test/scenarios/forms.json --inspect` 查看最终帧的 ID、角色和逻辑边界。要定位某一步，截取到该步的场景副本重新运行。
- 对其他 Rust 应用，在该应用的测试中用 `TestAppContext::new`、`new_entity` 和 `mount_root_view` 挂载其根视图，再用 `Scenario::parse(...).unwrap().run(&mut cx)` 执行。具体可参考 `crates/jian-ui-test/tests/scenarios.rs`。Gallery 示例只驱动 Gallery。
- 仅依赖已发布的 0.3.0 时，先检查 API。若没有新接口，用 `render_view`、`FrameSnapshot::bounds`、`click`、`key_down` 和 `window.dispatch_text_input` 编写 Rust 测试。每次布局变化后重新取帧，验证实体或语义值，避免把事件被消费当作操作成功。
- 独立 .op 文档先用 `jian check 文件.op --json` 验证结构。需要运行时行为时参考 `crates/jian-ui/tests/wgpu_and_op_dsl_view.rs` 和 `OpDslView::pump`。不要将嵌入的语义子节点当成原生点击目标，也不要为测试在生产构建开启 dev-asp。

## 编写能发现回归的场景

使用精确的角色和可访问名称，遇到重复名称就改用唯一且稳定的字符串 ID。点击前检查遮挡与禁用状态。拒绝点击时先查看失败步骤和阻挡层，避免盲点坐标或直接改状态。

顶层是 `{"steps":[...]}`。每步用 `op` 指定操作。支持 `click`、`click_role`、`key`、`text`、`resize`、`expect`、`expect_size`、`expect_absent`。字段和边界见 `crates/jian-ui-test/README.md`。

- 点击后验证**状态变化**。表单先查 `focused`，输入后查精确 `value`。中文提交、emoji 退格及窗口调整后保留选择是有效的回归用例。
- 改变尺寸后检查目标仍可点击。最小尺寸断言只测布局框，滚动、焦点陷阱、动画时间或外部服务结果优先写 Rust 断言。
- 默认走无 GPU 的逻辑测试。需要渲染证据时在示例命令末尾加 `--png /已有目录/新文件.png`，这一步需要 wgpu 适配器。批量截图可在一个测试套件内复用 `OffscreenRenderer`，调用 `render_wgpu_rgba8_with`。检查截图与断言是否一致。输入值、界面标签和截图可能含隐私，只在需要时保留。

返回首个失败步骤、目标、实际结果与预期，以及复现命令。区分断言失败、参数错误和图形环境问题。修复后重跑原失败场景和相邻视口，说明测试覆盖的应用、平台与限制。
