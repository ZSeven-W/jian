//! PNG artifacts and deterministic, environment-bound visual comparisons.
use super::{
    design::{self, DENSITIES, THEMES},
    session::Session,
};
use crate::fixtures::Fixtures;
use image::{ImageEncoder, Rgba, RgbaImage};
use jian_render::OffscreenRenderer;
use jian_ui::{Color, TestAppContext};
use serde_json::{json, Value};
use std::{fs, path::Path};

pub fn renderer(cx: &TestAppContext) -> Result<OffscreenRenderer, String> {
    OffscreenRenderer::new_headless()
        .map(|r| r.with_text_engine(cx.window.text_engine().clone()))
        .map_err(|e| e.to_string())
}

pub fn capture(
    cx: &mut TestAppContext,
    renderer: &mut OffscreenRenderer,
) -> Result<RgbaImage, String> {
    let (_, frame) = cx
        .render_wgpu_rgba8_with(renderer, Color::rgb_u8(15, 20, 30))
        .map_err(|e| e.to_string())?;
    RgbaImage::from_raw(frame.width, frame.height, frame.rgba8).ok_or("invalid readback".into())
}

pub fn png(cx: &mut TestAppContext) -> Result<Vec<u8>, String> {
    let pixels = capture(cx, &mut renderer(cx)?)?;
    let mut bytes = vec![];
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(
            pixels.as_raw(),
            pixels.width(),
            pixels.height(),
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

pub fn save_json(path: &Path, value: &Value) -> Result<(), String> {
    fs::write(
        path,
        serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}

pub fn compare(
    expected: &RgbaImage,
    actual: &RgbaImage,
    threshold: u8,
) -> Result<(u64, RgbaImage), String> {
    if expected.dimensions() != actual.dimensions() {
        return Err(format!(
            "image dimensions differ: {:?} vs {:?}",
            expected.dimensions(),
            actual.dimensions()
        ));
    }
    let mut count = 0;
    let diff = RgbaImage::from_fn(actual.width(), actual.height(), |x, y| {
        let a = actual.get_pixel(x, y);
        let b = expected.get_pixel(x, y);
        if a.0.iter().zip(b.0).any(|(&x, y)| x.abs_diff(y) > threshold) {
            count += 1;
            Rgba([255, 45, 108, 255])
        } else {
            let gray = a.0[1] / 4;
            Rgba([gray, gray, gray, 255])
        }
    });
    Ok((count, diff))
}

pub struct Matrix<'a> {
    pub out: &'a Path,
    pub baseline: Option<&'a Path>,
    pub fonts: &'a [Vec<u8>],
    pub threshold: u8,
    pub gpu: bool,
}

impl Matrix<'_> {
    pub fn run(&self) -> Result<Value, String> {
        if self.baseline.is_some() && (!self.gpu || self.fonts.is_empty()) {
            return Err("a visual comparison requires --png and --font".into());
        }
        fs::create_dir_all(self.out).map_err(|e| e.to_string())?;
        let mut gpu = None;
        let mut cases = vec![];
        let mut failed = 0;
        let mut environment = json!({"os":std::env::consts::OS,"arch":std::env::consts::ARCH,
            "fonts":self.fonts.iter().map(|b|blake3::hash(b).to_hex().to_string()).collect::<Vec<_>>(),
            "dpr":1,"time_ms":0});
        if let Some(dir) = self.baseline {
            if dir.canonicalize().ok() == self.out.canonicalize().ok() {
                return Err("choose a separate output directory".into());
            }
        }
        for mode in THEMES {
            for density in DENSITIES {
                for (width, height) in [(390, 844), (1180, 820)] {
                    for (locale,title) in [("en","A long artboard name used for text overflow and layout verification — 0123456789"),("zh","首页设计稿 · 组件状态与多语言布局验证") ]{
                        let mut session=Session::new("forms",None,&Fixtures::default(),design::theme(mode,density)?,self.fonts,title)?;
                        session.cx.window.resize(width as f32,height as f32,1.);
                        let plan=crate::Scenario::parse(r#"{"steps":[{"op":"click","id":"kit-input-name"},{"op":"expect","role":"textInput","label":"Layer Name","focused":true,"visible":true}]}"#)?;
                        let result=plan.run(&mut session.cx);
                        let name=format!("{mode}-{density}-{locale}-{width}");
                        let tree=session.cx.inspect().map_err(|e|e.to_string())?;
                        let input=tree.find(accesskit::Role::TextInput,"Layer Name",None).map_err(|e|e.to_string())?;
                        let mut ok=result.ok && input.value.as_deref()==Some(title) &&
                            input.bounds.origin.x>=0. && input.bounds.origin.x+input.bounds.size.x<=width as f32 &&
                            (density!="touch"||input.bounds.size.y>=44.);
                        let mut row=json!({"name":name,"result":result,"width":width,"height":height,"input_height":input.bounds.size.y});
                        if self.gpu{
                            if gpu.is_none(){
                                let r=renderer(&session.cx)?;
                                let info=r.context().adapter().get_info();
                                environment["adapter"]=json!([info.name,format!("{:?}",info.backend),info.driver_info]);
                                if let Some(dir)=self.baseline{
                                    let old:Value=serde_json::from_slice(&fs::read(dir.join("matrix.json")).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
                                    if old["environment"]!=environment{return Err("baseline GPU, platform or font set differs".into())}
                                }
                                gpu=Some(r);
                            }
                            let actual=capture(&mut session.cx,gpu.as_mut().unwrap())?;
                            let file=format!("{name}.png");
                            actual.save(self.out.join(&file)).map_err(|e|e.to_string())?;
                            if let Some(dir)=self.baseline{
                                let old=image::open(dir.join(&file)).map_err(|e|format!("{file}: {e}"))?.to_rgba8();
                                let (count,diff)=compare(&old,&actual,self.threshold)?;
                                row["different_pixels"]=json!(count);
                                if count>0{
                                    ok=false;
                                    diff.save(self.out.join(format!("{name}.diff.png"))).map_err(|e|e.to_string())?;
                                }
                            }
                        }
                        row["ok"]=json!(ok);
                        failed+=usize::from(!ok);
                        cases.push(row);
                    }
                }
            }
        }
        let report = json!({"ok":failed==0,"count":cases.len(),"failed":failed,"environment":environment,"cases":cases});
        save_json(&self.out.join("matrix.json"), &report)?;
        Ok(report)
    }
}
