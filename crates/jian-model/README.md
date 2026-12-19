# 让 AI 给 Jian UI 做一个会跳的角色

《跳跳云朵岛》里的团子由 32 个命名部件组成。可以单独改一只耳朵，或者让 AI 给它换件格纹衫。设计稿保存在 [rabbit.json](examples/rabbit.json)，游戏直接读取[带骨骼、动作和贴图的 GLB](../jian-gallery/assets/rabbit.glb)。

![彩虹庭院与远处的草莓城堡](docs/courtyard.jpg)

## 先试玩

在装有 Rust stable 和系统编译工具的电脑上执行。需要 wgpu 支持的图形设备。

```sh
git clone -b feat/jian-3d-modeling --single-branch https://github.com/ZSeven-W/jian.git
cd jian
cargo run --locked --release -p jian-gallery -- --mochi
```

从彩虹庭院出发，去六座不同高度的岛上摘星星。WASD 或方向键控制移动，按空格起跳，在空中再按一次可以二段跳。按住鼠标左键拖动，或用 Q 和 E 转动镜头，滚轮缩放，V 回到角色背后，R 回到上次落脚的岛。左上角的小地图随镜头转动，红点是你，星标是还没有收集的星星。点右上角「换装」，可以换衣服、转身看背包，返回时会保留进度。

![从彩虹庭院起跳](docs/flight.jpg)

![在衣橱里查看模型](docs/mochi.jpg)

## 只用 GPT 对话框也能改角色

把 [rabbit.json](examples/rabbit.json) 作为文件交给 GPT，或者复制其中的 JSON，接着发送下列提示。对话框只需返回文本，本机的 Jian Model 负责编译、检查和预览。

> 你是这只小兔的 3D 建模师。只输出一份完整的合法 JSON，不要省略部件、不要 Markdown。保留所有 id、parent 和 clips。修改 left_ear，把 size 的 Y 从 0.845 调到 1.014，offset 的 Y 改成 0.3935，让耳根留在原地。把 left_lining 的 size 的 Y 改成 0.72，at 的 Y 改成 0.4405。把 body 的 color 改成 #27beaa，pattern 改成 checks。其余字段保持不变。

把返回的完整内容保存为仓库根目录下的 `mint.json`，按下文的 build 和 preview 命令验证。如果编译报错，把错误原文、JSON 和 `cargo run --release -p jian-model -- schema` 的输出一起交给 GPT。若耳朵穿模，把正面和背面 PNG 交给支持看图的 GPT，指定只修改对应部件。

## 让 AI 改一次模型

打开能读写本地文件、运行命令的编程助手，把工作目录设为仓库根目录。复制这段话就能开始。

> 读 crates/jian-model/README.md 和 examples 里的 rabbit.json。复制一份为 mint.json。把 body 改为 #27beaa 的 checks 格纹。只把 left_ear 加长 20%，同步调整 left_lining 的位置和尺寸，保持右耳和其他部件不变。保留 wave 和 hop。用 jian-model 导出 mint.glb，生成正面和背面 PNG，检查耳朵、背包和动作。用 --mochi mint.glb 打开游戏。

等价的手动操作是先复制 [rabbit.json](examples/rabbit.json) 到仓库根目录，命名为 `mint.json`，用编辑器调整参数，然后执行下面的命令。

```sh
cargo run --locked --release -p jian-model -- build mint.json mint.glb
cargo run --locked --release -p jian-model -- inspect mint.glb
cargo run --locked --release -p jian-model -- preview mint.glb front.png 0 8 wave 0.5
cargo run --locked --release -p jian-model -- preview mint.glb back.png 160 8 hop 0.25
cargo run --locked --release -p jian-model -- drop mint.glb
cargo run --locked --release -p jian-gallery -- --mochi mint.glb
```

游戏里也能直接拖入自包含 GLB。重新构建同一路径的 GLB 时，桌面示例会在约半秒内检测修改。导入出错时保留原角色，原因写入终端。载入新模型时根据静止姿势自动居中和缩放，物理碰撞体仍沿用示例的直立胶囊。优先播放 `wave` 和 `hop`，缺少对应动作时使用第一段动画，静态模型则显示原姿势。

## 通过 MCP 直接建模

已有支持 stdio MCP 的 AI 客户端时，可以给它配置本地建模工具。先运行 `cargo build --locked --release -p jian-model`。下面是常见 JSON 配置示例，把两处绝对路径换成自己的路径。Windows 下程序名包含 `.exe`。模型目录可以换成新建的空目录，若要使用示例，把 rabbit.json 放进去。

```json
{
  "mcpServers": {
    "jian-model": {
      "command": "/absolute/path/to/jian/target/release/jian-model",
      "args": ["mcp", "/absolute/path/to/models"]
    }
  }
}
```

AI 客户端负责理解自然语言。Jian Model 在本地执行建模、渲染和导出。MCP 服务通过标准输入输出通讯，不监听网络端口。它与驱动应用界面的 `jian dev --mcp` 各自独立。

| 工具 | 使用方法 |
| --- | --- |
| `model_create` | 提交一份部件描述，返回网格数、骨骼、动作及空间边界 |
| `model_open` | 用 `{"name":"rabbit"}` 打开指定模型目录中的 rabbit.json |
| `model_inspect` | 查看当前部件、父子关系和关键帧 |
| `model_edit` | 传 `{"id":"body","patch":{"color":"#27beaa","pattern":"checks"}}`。新 ID 添加部件，`remove: true` 删除，字段设为 null 恢复默认值 |
| `model_animate` | 传入动作名称与 tracks，按名称新增或替换动画 |
| `model_preview` | 传 `{"yaw":30,"pitch":10,"clip":"wave","seconds":0.5}`，返回 Jian UI 渲染的 PNG |
| `model_simulate` | 传 `{"impulse":[1,0,0]}`，用模型包围盒做两秒落体测试，返回首次接触时刻和轨迹 |
| `model_undo` | 撤销上次成功修改，最多保留 12 份历史。无效操作不会改变当前模型 |
| `model_export` | 传 `{"name":"mint"}` 写出 mint.json 和 mint.glb。使用新名字，已有文件会保留 |

第一次从零建模，可以这样说。

> 用 model_create 做一只奶油色小熊，头比身体大一圈，圆耳朵、巧克力色鼻尖、薄荷格纹背包。头、两只耳朵和背包分别命名。把耳朵挂在头部下面。用 model_animate 加一个歪头的 wave 动作。看正面和侧面预览，检查眼睛有没有陷进脸里，调整后导出为 bear。

### 模型格式

`jian-model schema` 输出模型的 JSON Schema。下面的小例子包含可动关节和条纹贴图。

```json
{
  "name":"Sprout",
  "parts":[
    {"id":"pot","kind":"cylinder","at":[0,0.28,0],"size":[0.74,0.56,0.74],"color":"#ed8454","pattern":"stripes"},
    {"id":"leaf","parent":"pot","kind":"sphere","at":[0,0.25,0],"offset":[0,0.34,0],"size":[0.36,0.8,0.18],"color":"#51bc83","blend_parent":0.3}
  ],
  "clips":[{"name":"wave","tracks":[{"part":"leaf","channel":"rotate","keys":[[0,0,0,-18],[0.6,0,0,18],[1.2,0,0,-18]]}]}]
}
```

- 坐标采用右手系，Y 向上，默认正面朝 +Z。长度单位为米。部件的 `at` 指定父坐标系中的关节位置，`offset` 指定网格中心相对关节的偏移。旋转用 XYZ 欧拉角，单位为度。动画关键帧使用绝对局部值，第一列为秒。
- `kind` 支持 group、box、sphere、cylinder、cone、torus、lathe 和 mesh。曲面可设置 6 到 64 个分段。lathe 输入从下到上的 `profile` 半径和高度对，mesh 输入 `vertices`、三角形 `indices` 和可选 `uv`。
- 每个部件有一根同名骨骼。默认刚性绑定，`blend_parent` 设置底部受父骨骼的影响，向顶部衰减。部件尺寸不会缩放子部件。使用 `image` 嵌入 Base64 PNG/JPEG 或用 `pattern` 生成 stripes、checks、dots、wood 纹理。颜色会与纹理相乘。
- 一份描述最多 256 个部件、30 万顶点。默认动画插值为线性，旋转使用四元数。导出后用 Jian UI 读回验证。可继续在 Blender 中编辑 GLB，保留 JSON 供 AI 逐项修改。当前工具从 JSON 恢复可编辑部件，任意 GLB 只做查看和播放。

[查看 Rust 视口、模型和物理 API](../jian-ui/VIEWPORT_3D.md)
