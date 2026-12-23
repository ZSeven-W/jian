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

## 加载贴图、骨骼模型和物理世界

要运行《跳跳云朵岛》或让 AI 制作可编辑的 GLB，参见 [Jian Model](../jian-model/README.md)。在应用的 Cargo.toml 里把 `jian-ui` 指向本分支，开启 `game-3d`，也可只开启 `model-3d` 或 `physics-3d`。

```toml
jian-ui = { git = "https://github.com/ZSeven-W/jian", branch = "feat/jian-3d-modeling", features = ["game-3d"] }
```

纹理使用顶端为原点的 UV。可以调用 `decode_texture(bytes)` 解码 PNG、JPEG 或 WebP，再用 `Mesh3d::cube().with_texture(texture)?` 绑定。自定义网格先调用 `with_uvs`，可选 `with_normals`。支持重复、镜像和边缘钳制，最近邻与线性过滤。正的 `cutoff` 会让渲染和射线拾取都忽略透明像素。

在创建视图时加载一次模型。下面的函数可以直接使用仓库内的 rabbit.glb 测试。

```rust
use jian_ui::{prelude::*, scene3d::*};

fn character(model: &Model3d, time: f32) -> Result<Viewport3d, String> {
    let mut scene = Scene3d::default();
    let clip = model.clips().iter().position(|c| c.name == "wave");
    scene.objects = model.pose(100, Mat4::from_translation(-Vec3::Y), clip, time, Playback3d::Loop)?;
    Ok(viewport_3d(scene))
}
```

- `Model3d::from_bytes` 接受 GLB 和内嵌资源的 glTF 2.0。分离的缓冲或图片用 `from_bytes_with` 由调用方解析 URI。读取默认场景中的三角网格、基础颜色、贴图、法线、UV、骨骼和逆绑定矩阵。对象 ID 依次递增，`part_names()` 与返回对象顺序一致。
- `pose` 的时间单位为秒，支持单次、循环、静止姿势、阶梯、线性与三次样条插值。当前以 CPU 完成每顶点最多四个关节的线性混合蒙皮，让拾取和 GPU 共用变形后的网格。
- `jian_ui::physics3d::Physics3d` 封装 Rapier。通过 `insert` 传入刚体和碰撞体构造器，`impulse` 施加冲量，`advance(dt)` 用 120 Hz 固定步长推进并限制追帧。也可用 `step()` 精确前进一步。用 `transform` 同步物体，`touching` 检查碰撞或传感器重叠。参考[跳跃判定](../jian-gallery/src/mochi_game.rs)。

## 当前范围

当前入口为 Rust 组件和 `Painter::draw_scene_3d`。需要实现该绘制方法的宿主，例如内置 wgpu 后端。默认的二维 Painter 返回 false。`.op` 文档尚无对应节点。

默认使用双面三角形、环境光和单个方向光。支持不透明和透明裁切，尚未实现半透明排序、完整 PBR、稀疏访问器、压缩网格或变形目标。设置 `scene.shadow = Some((Vec3::ZERO, 15.0))` 可启用方向光阴影贴图，参数是中心和正交半宽，单位为世界坐标。实体网格投影，透明裁切物体只接收阴影。设置 `scene.fog = Some((Color::WHITE, 9.0, 36.0))` 可控制远景雾。自发光纹理设置 `unlit = true`，天空会保留原色。拾取逐三角形检查，适合小场景。单个视口最长边最多渲染 4096 像素。

## 验证

```sh
cargo test -p jian-widgets scene3d
cargo test -p jian-ui --test viewport3d
cargo test -p jian-gallery --lib island::tests::play_through
cargo test -p jian-model
cargo test -p jian-gallery --test mochi
cargo test -p jian-ui --features game-3d
cargo check -p jian-ui --features game-3d --target wasm32-unknown-unknown
```

设置 `JIAN_ISLAND_FRAMES` 为已存在的目录后运行游戏测试，可以保存开局、收集、过门和重置等阶段的 GPU 渲染截图。WebAssembly 编译检查仅验证构建。

## 浏览器画布

在 wasm32 上使用 `WgpuWindowHost::new_with_raw_surface_async` 可以将同一份 JianUI 视图挂到浏览器画布。该入口先请求 WebGPU 设备。如果 WebGPU 不可用，Jian 会在选择 WebGL2 适配器时传入目标画布。调用前请保留一张尚未获取绘图上下文的画布。

使用 `WebCanvasWindowHandle` 时，让承载画布的 `JsValue` 保持地址稳定，并确保其生命周期覆盖宿主。例如可用 `Box<JsValue>` 保存画布，先销毁宿主，再释放这个对象。挂载根视图后，在浏览器的动画帧中调用 `present_surface_frame`。尺寸变化时，先更新画布的物理宽高，再对宿主调用 `resize`。`graphics_backend()` 可用于确认实际选中的图形后端。

## 动画、阴影与逐帧读回

- 同一网格需要多次摆姿势时，调用 `Mesh3d::bind_skin` 绑定每顶点最多四个权重，随后用 `pose_skin` 更新关节矩阵。单个调色板支持 1 到 256 个关节。顶点着色器在颜色和阴影通道读取同一姿态，镜像与非等比缩放会校正法线方向。CPU 拾取按需计算当前姿态。需要导出变形顶点时可调用 `Mesh3d::skinned`。
- 固定模型可用 `stable_shadow_volume` 为包围球预留阴影纹素。跟随视角移动的相机可用 `scene.shadow = scene.camera.fitted_shadow(aspect, scene.light_direction, distance, 2048)`。参数分别为宽高比、光源方向、覆盖距离和深度贴图边长。
- 原生离屏宿主可以用 `render_offscreen_frame` 读取带 UI 的完整帧，也可以用 `render_viewport_rgba8` 单独渲染一个 3D 视口。映射帧持有读回缓冲区，交给编码器后及时释放即可复用。行宽不符合 GPU 对齐要求时会返回去除行填充的连续像素。
- 导入 glTF 后保留压缩贴图。上传 GPU 时按需解码，显式调用 `pixels()` 后会保留解码结果供后续 CPU 操作。设备重建后仍能使用原始数据重新上传。
