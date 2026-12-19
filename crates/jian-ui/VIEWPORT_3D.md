# Jian UI 3D 视口

在 Jian 仓库根目录运行 `cargo run -p jian-gallery -- --island`。点击岛上的三颗金色宝石，每收集一颗就会移走一根门闩。最后一根消失后，小兔跳过爱心门。右上角可以转动相机或重来。

## 在界面里放一个可点击的立方体

下面的视图可以直接交给 `WgpuWindowHost`。相机默认位于 (0, 0, 5)，朝向原点。点击方块会改变颜色。把视口作为布局子节点时可以用 `.w(320.).h(240.)` 指定尺寸，也可以让它填满父元素。

```rust
use jian_ui::{prelude::*, scene3d::*};

#[derive(Default)]
struct Cube { selected: bool }

impl Render for Cube {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cube = cx.entity();
        let mut scene = Scene3d::default();
        let color = if self.selected { Color::GREEN } else { Color::RED };
        scene.objects.push(Object3d::cuboid(42, Vec3::ZERO, Vec3::ONE, color));
        div().size_full().bg(Color::BLACK).child(
            viewport_3d(scene).on_pick(move |hit, _, app| {
                if hit.id == 42 {
                    cube.update(app, |model, cx| {
                        model.selected = !model.selected;
                        cx.notify();
                    });
                }
            })
        )
    }
}
```

## 从立方体到《爱心门》

- [岛屿和模型](../jian-gallery/src/island_world.rs)里，`GATE` 是一张 13 列、10 行的字符画。每个有颜色的格子生成一个长方体，空格跳过。80 块积木共享 `Mesh3d::cube()` 的几何数据。宝石通过 `Mesh3d::new(positions, indices)` 自定义三角网格，三个实例共用同一份顶点和索引。
- [场景和游戏状态](../jian-gallery/src/island.rs)里，宝石的 ID 是 1、2、3。点击会沿相机射线选中最近的三角形。命中结果含物体 ID、三角形序号、世界坐标和朝向相机的法线。每颗宝石都能单独旋转、浮动和消失。
- 场景采用右手坐标系，Y 轴朝上，角度用弧度。用 `Mat4::from_scale_rotation_translation` 设置缩放、旋转和平移。用 `Camera3d::project` 把世界坐标投到界面上。投影和 `Scene3d::pick` 都使用视口的逻辑像素边界，传入窗口内坐标，无需额外乘屏幕缩放系数。
- [桌面宿主](../jian-gallery/src/desktop.rs)提供时间并请求重绘。每次渲染都在同一窗口里先画场景，再画计数和按钮。点击按钮由 Jian UI 的普通事件分发处理。静态场景可传入 `Arc<Scene3d>` 复用快照。
- [GPU 绘制](../jian-render/src/viewport3d.rs)为每个视口维护独立颜色和深度附件。连续使用同一网格的物体合批绘制，场景纹理直接交给二维管线进行裁剪和合成。建议复用已有网格，避免每帧重建顶点数组。

## 当前范围

当前入口为 Rust 组件和 `Painter::draw_scene_3d`。需要实现该绘制方法的宿主，例如内置 wgpu 后端。默认的二维 Painter 返回 false。`.op` 文档尚无对应节点。

当前支持透视相机、双面不透明三角形、纯色材质、环境光和单个方向光。视口背景透明，物体颜色仅使用 RGB。暂未实现纹理贴图、半透明材质排序、模型文件导入、骨骼动画或物理模拟。拾取逐三角形检查，适合小场景。游戏示例中的小兔按预设路径跳跃。

## 验证

```sh
cargo test -p jian-widgets scene3d
cargo test -p jian-ui --test viewport3d
cargo test -p jian-gallery --lib island::tests::play_through
cargo check -p jian-ui --target wasm32-unknown-unknown
```

设置 `JIAN_ISLAND_FRAMES` 为已存在的目录后运行游戏测试，可以保存开局、收集、过门和重置等阶段的 GPU 渲染截图。WebAssembly 编译检查仅验证构建。
