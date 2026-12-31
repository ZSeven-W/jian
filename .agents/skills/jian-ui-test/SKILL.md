---
name: jian-ui-test
description: 为原生 Jian UI 与 .op 文档编写、录制、回放无头测试，使用 MCP Inspector、视觉差异和性能报告诊断回归。Use for Jian UI headless interaction testing, selector repair and visual regression.
---

# Jian UI 无头测试

确定当前要测的根视图和可观察的成功条件。使用合成数据。无头运行应用代码仍可能产生副作用，给自有视图注入替身。截图、辅助功能文本、录制和 ASP 检查可能包含用户内容。

## 找到真实入口

- 检查 `jian-ui-test --version`。0.4 起可直接运行。源码仓库可用 `cargo run --locked -p jian-ui-test --` 代替命令名。0.3 项目使用当时的 `TestAppContext`、`render_view` 和 `FrameSnapshot::bounds`，更新布局后重新定位。
- 自有 Rust 应用在测试中挂载实际的 `Render` 根，使用 `Scenario::parse(...).unwrap().run(&mut cx)`。内置示例只覆盖其对应的应用。先用 `jian-ui-test run @editor` 和 `jian-ui-test run @forms` 检查环境。
- 对独立文档先运行 `jian check app.op --json`，再用 `jian-ui-test inspect --op app.op` 和 `jian-ui-test run flow.json --op app.op`。可用 `--fixtures fixtures.json` 提供内存存储和 HTTP 响应。
- 开发态启动 `jian-ui-test mcp --app editor` 或 `jian-ui-test mcp --op app.op`。同一 stdio 会话内先 `ui_inspect`，再 `ui_run`、`ui_audit`。需要时用 `ui_screenshot` 或 `ui_asp_inspect`。工具只控制已挂载的视图，不能附加到任意系统窗口。

## 用语义意图驱动界面

- 在支持该功能的源码版本中，先用 `jian-ui-test context --app editor` 查看声明，再在一个 `jian-ui-test mcp --agent-only --app editor` 会话内调用 `ui_context`。以当前会话返回的 revision 为准。
- 只选择当前列出的意图和动作。先给 `ui_act` 传 `preview: true` 检查可用性，执行后核对 changed 与 removed。遇到 stale revision 就重新观察。不要把预检当成用户授权。
- 输入框先 click 获取焦点，再用新版本 commit。默认不会返回输入框内容，仍要用合成数据。未声明的操作、不可用控件或人工确认步骤应交还用户，不能改用坐标、原始自动化工具或关闭保护来绕过。
- 真实窗口测试仅用 GitHub 托管的独立 Xvfb 任务。本机只执行内存交互和离屏渲染。

## 从操作得到回归场景

JSON 顶层为非空 `steps`。用 `click` 加稳定字符串 ID，或用 `click_role` 加精准的 `role`、`label` 和可选祖先 ID `within`。视口使用逻辑像素。通过 `expect` 的 `value`、`focused`、`disabled`、`visible` 或 `expect_state` 验证结果。用 `wait_for` 和 `advance` 驱动虚拟时间，不依赖真实睡眠。输入法测试分别检查预编辑和提交。

- 用 `jian-ui-test run actions.json --app editor --record generated.json` 生成断言，并复查它们是否符合业务目标。录制包含输入，使用新文件和合成数据。
- 失败时查看退出码、首个失败步骤、命中路径、遮挡层和待处理任务。用 `--out 新目录` 保存报告与失败截图。逻辑测试无需 GPU，截图需 wgpu。先区分环境失败与业务失败。
- 仅对已经失效且有唯一备用定位信息的 ID 使用 `--repair repaired.json`。对固定坐标文档，可用 `jian-ui-test fix-op app.op --out candidate.op` 生成候选副本。检查差异、重新验证原断言，不覆盖原件，不删除断言，不绕过禁用、遮挡或重名。
- 视觉对比固定字体、平台和 GPU。用 `matrix --png --font 路径 --out 基线目录` 后，在新目录中加 `--baseline 基线目录`。先检查差异图，再判断是否应更新基线。
- 对性能问题运行 `jian-ui-test profile --gpu --runs 20`，区分布局、绘制、GPU 提交与读回和整体帧时。报告设备、样本数、分位数及正确性对照。

命令细节见源码中的 `crates/jian-ui-test/README.md` 或发行包的 `JIAN-UI-TEST.md`。交付时说明复现命令、失败步骤、修复后的断言和实际覆盖范围。
