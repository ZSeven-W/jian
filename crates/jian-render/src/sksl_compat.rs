//! Lightweight legacy SkSL -> GLSL 450 fragment shader preprocessor (~150 lines).
//!
//! Converts SkSL scalar/vector/matrix aliases (`half`, `float2..4`, `half2..4`,
//! `float2x2..4x4`), `uniform` declarations, and `half4 main(float2 fragCoord)`
//! into a standard GLSL 450 fragment shader ready for `naga::front::glsl`.

use crate::error::RenderError;

/// One user uniform extracted from an SkSL program, packed into a std140 vec4 slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkslUniformSlot {
    pub name: String,
    /// Arity in floats: 1 = float, 2 = vec2, 3 = vec3, 4 = vec4.
    pub arity: u8,
    /// Index in the `vec4 user_uniforms[16]` uniform array.
    pub slot_index: usize,
}

/// Output of SkSL -> GLSL 450 preprocessing.
#[derive(Debug, Clone)]
pub struct PreprocessedSksl {
    pub glsl_fragment_source: String,
    pub uniform_slots: Vec<SkslUniformSlot>,
}

/// Preprocess legacy SkSL (`half4 main(float2 fragCoord)`) into GLSL 450.
pub fn preprocess_sksl_to_glsl450(sksl: &str) -> Result<PreprocessedSksl, RenderError> {
    if sksl.trim().is_empty() {
        return Err(RenderError::ShaderCompile("empty SkSL source".to_string()));
    }

    let mut uniform_slots: Vec<SkslUniformSlot> = Vec::new();
    let mut body_lines: Vec<String> = Vec::new();

    for raw_line in sksl.lines() {
        let trimmed = raw_line.trim();
        if let Some(rest) = trimmed.strip_prefix("uniform ") {
            if let Some(slot) = parse_uniform_decl(rest, uniform_slots.len())? {
                if uniform_slots.len() >= 16 {
                    return Err(RenderError::ShaderCompile(
                        "legacy SkSL supports at most 16 uniforms".to_string(),
                    ));
                }
                uniform_slots.push(slot);
                continue;
            }
        }
        body_lines.push(rewrite_sksl_tokens(raw_line));
    }

    let mut body = body_lines.join("\n");
    // Rewrite entrypoint signature `vec4 main(vec2 <arg>)` -> `vec4 sksl_main(vec2 <arg>)`.
    if !rewrite_entrypoint(&mut body) {
        return Err(RenderError::ShaderCompile(
            "SkSL source must declare `half4 main(float2 ...)` or `vec4 main(vec2 ...)`"
                .to_string(),
        ));
    }

    // Build GLSL 450 wrapper with fixed uniform bindings matching CustomShaderPass.
    let mut glsl = String::with_capacity(body.len() + 1024);
    glsl.push_str("#version 450\n");
    glsl.push_str("layout(location = 0) in vec2 v_local_pos;\n");
    glsl.push_str("layout(location = 1) in vec2 v_screen_pos;\n");
    glsl.push_str("layout(location = 0) out vec4 out_color;\n");
    glsl.push_str(
        "layout(set = 1, binding = 0) uniform ShaderFrameUniform {\n\
         \tvec4 u_bounds;\n\
         \tvec4 u_radii;\n\
         \tvec4 u_meta;\n\
         \tuvec4 u_ids;\n\
         \tvec4 u_user[16];\n\
         } u_frame;\n",
    );

    // Emit accessor defines for each declared SkSL uniform.
    for slot in &uniform_slots {
        let accessor = match slot.arity {
            1 => format!("u_frame.u_user[{}].x", slot.slot_index),
            2 => format!("u_frame.u_user[{}].xy", slot.slot_index),
            3 => format!("u_frame.u_user[{}].xyz", slot.slot_index),
            _ => format!("u_frame.u_user[{}]", slot.slot_index),
        };
        glsl.push_str(&format!("#define {} ({})\n", slot.name, accessor));
    }

    // Standard SkSL helpers not present in core GLSL.
    glsl.push_str("float saturate(float x) { return clamp(x, 0.0, 1.0); }\n");
    glsl.push_str("vec2 saturate(vec2 x) { return clamp(x, 0.0, 1.0); }\n");
    glsl.push_str("vec3 saturate(vec3 x) { return clamp(x, 0.0, 1.0); }\n");
    glsl.push_str("vec4 saturate(vec4 x) { return clamp(x, 0.0, 1.0); }\n");

    // Rounded-box SDF mask for clean rounded-rect clipping.
    glsl.push_str(
        "float jian_sd_rbox(vec2 p, vec2 b, vec4 r) {\n\
         \tvec2 rx = (p.x < 0.0) ? vec2(r.x, r.w) : vec2(r.y, r.z);\n\
         \tfloat rad = (p.y < 0.0) ? rx.x : rx.y;\n\
         \tvec2 q = abs(p) - b + vec2(rad);\n\
         \treturn min(max(q.x, q.y), 0.0) + length(max(q, vec2(0.0))) - rad;\n\
         }\n",
    );

    glsl.push_str(&body);
    glsl.push_str("\nvoid main() {\n");
    glsl.push_str("\tvec2 half_size = u_frame.u_bounds.zw * 0.5;\n");
    glsl.push_str("\tfloat max_r = min(half_size.x, half_size.y);\n");
    glsl.push_str("\tvec4 radii = clamp(u_frame.u_radii, vec4(0.0), vec4(max_r));\n");
    glsl.push_str("\tfloat d = jian_sd_rbox(v_local_pos - half_size, half_size, radii);\n");
    glsl.push_str(
        "\tfloat aa = max(max(length(dFdx(v_local_pos)), length(dFdy(v_local_pos))), 0.75);\n",
    );
    glsl.push_str("\tfloat cov = 1.0 - smoothstep(-0.5 * aa, 0.5 * aa, d);\n");
    glsl.push_str("\tvec4 raw = sksl_main(v_local_pos);\n");
    glsl.push_str("\tfloat a = clamp(raw.a * u_frame.u_meta.x * cov, 0.0, 1.0);\n");
    glsl.push_str("\tif (a <= 0.0001) { discard; }\n");
    glsl.push_str("\tout_color = vec4(clamp(raw.rgb, vec3(0.0), vec3(1.0)) * a, a);\n");
    glsl.push_str("}\n");

    Ok(PreprocessedSksl {
        glsl_fragment_source: glsl,
        uniform_slots,
    })
}

fn parse_uniform_decl(
    rest: &str,
    slot_index: usize,
) -> Result<Option<SkslUniformSlot>, RenderError> {
    let decl = rest.split(';').next().unwrap_or("").trim();
    let mut parts = decl.split_whitespace();
    let Some(ty) = parts.next() else {
        return Ok(None);
    };
    let Some(name_raw) = parts.next() else {
        return Ok(None);
    };
    let name = name_raw.trim_end_matches(';').to_string();
    let arity = match ty {
        "float" | "half" | "int" => 1,
        "float2" | "half2" | "vec2" => 2,
        "float3" | "half3" | "vec3" => 3,
        "float4" | "half4" | "vec4" => 4,
        other => {
            return Err(RenderError::ShaderCompile(format!(
                "unsupported SkSL uniform type '{other}'"
            )));
        }
    };
    Ok(Some(SkslUniformSlot {
        name,
        arity,
        slot_index,
    }))
}

fn rewrite_sksl_tokens(line: &str) -> String {
    // Strip single-line comments before token rewriting so comments do not break parsing.
    let code = match line.find("//") {
        Some(idx) => &line[..idx],
        None => line,
    };
    let mut out = String::with_capacity(code.len() + 16);
    let bytes = code.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let ident = &code[start..i];
            out.push_str(map_sksl_ident(ident));
        } else {
            out.push(bytes[i] as char);
            i += 1;
        }
    }
    out
}

fn map_sksl_ident(ident: &str) -> &str {
    match ident {
        "half" => "float",
        "half2" | "float2" => "vec2",
        "half3" | "float3" => "vec3",
        "half4" | "float4" => "vec4",
        "half2x2" | "float2x2" => "mat2",
        "half3x3" | "float3x3" => "mat3",
        "half4x4" | "float4x4" => "mat4",
        "int2" => "ivec2",
        "int3" => "ivec3",
        "int4" => "ivec4",
        other => other,
    }
}

fn rewrite_entrypoint(body: &mut String) -> bool {
    for pat in ["vec4 main(", "vec4 main ("] {
        if let Some(pos) = body.find(pat) {
            body.replace_range(pos..pos + pat.len(), "vec4 sksl_main(");
            return true;
        }
    }
    false
}
