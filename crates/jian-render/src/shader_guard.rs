//! `naga::Module` IR static safety guard for custom WGSL and legacy SkSL shaders.
//!
//! Enforces:
//! 1. Zero compute shaders (`ShaderStage::Compute` rejected).
//! 2. Zero recursion (DFS cycle detection over the function call graph).
//! 3. Bounded loops only: rejects unbounded loops (`loop {}`, `while (true) {}`,
//!    or non-constant bounds) and only allows compile-time constant loops with
//!    trip count `<= 64`.
//! 4. Expression budget: total IR expressions across the module `<= 2048`.

use std::collections::{HashMap, HashSet};

use naga::{
    BinaryOperator, Block, Expression, Function, Handle, Literal, Module, ShaderStage, Statement,
};

use crate::error::RenderError;
use crate::sksl_compat::{preprocess_sksl_to_glsl450, SkslUniformSlot};

/// Maximum statically verified iterations permitted for any loop in a custom shader.
pub const MAX_CONST_LOOP_ITERATIONS: u64 = 64;

/// Maximum total `naga` IR expressions permitted in a custom shader module.
pub const MAX_IR_EXPRESSIONS: usize = 2048;

/// Maximum custom shader nodes permitted per rendered frame before graceful fallback.
pub const MAX_SHADER_NODES_PER_FRAME: usize = 16;

/// Summary metrics produced by auditing a `naga::Module`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShaderAuditStats {
    pub expression_count: usize,
    pub loop_count: usize,
    pub max_loop_bound: u64,
}

/// Parse, validate, and statically audit a WGSL module.
pub fn validate_and_audit_wgsl(wgsl: &str) -> Result<(Module, ShaderAuditStats), RenderError> {
    let module = naga::front::wgsl::parse_str(wgsl)
        .map_err(|e| RenderError::ShaderCompile(e.emit_to_string(wgsl)))?;
    let stats = validate_and_audit_module(&module)?;
    Ok((module, stats))
}

/// Preprocess legacy SkSL -> GLSL 450, parse via `naga::front::glsl`, statically
/// audit the IR, and emit validated WGSL ready for `wgpu`.
pub fn compile_legacy_sksl_to_wgsl(
    sksl: &str,
) -> Result<(String, Vec<SkslUniformSlot>, ShaderAuditStats), RenderError> {
    let preprocessed = preprocess_sksl_to_glsl450(sksl)?;
    let mut frontend = naga::front::glsl::Frontend::default();
    let options = naga::front::glsl::Options::from(ShaderStage::Fragment);
    let module = frontend
        .parse(&options, &preprocessed.glsl_fragment_source)
        .map_err(|e| RenderError::ShaderCompile(format!("GLSL parse failed: {e:?}")))?;

    let stats = validate_and_audit_module(&module)?;

    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    );
    let info = validator
        .validate(&module)
        .map_err(|e| RenderError::ShaderCompile(format!("naga validation failed: {e}")))?;

    let wgsl =
        naga::back::wgsl::write_string(&module, &info, naga::back::wgsl::WriterFlags::empty())
            .map_err(|e| RenderError::ShaderCompile(format!("WGSL emission failed: {e}")))?;

    Ok((wgsl, preprocessed.uniform_slots, stats))
}

/// Run `naga::valid::Validator` plus all static safety guards on `module`.
pub fn validate_and_audit_module(module: &Module) -> Result<ShaderAuditStats, RenderError> {
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    );
    validator
        .validate(module)
        .map_err(|e| RenderError::ShaderCompile(format!("naga validation failed: {e}")))?;

    // 1. Reject compute shaders (ZERO compute shader invariant).
    for ep in &module.entry_points {
        if ep.stage == ShaderStage::Compute {
            return Err(RenderError::ShaderGuardViolation(
                "compute shaders are forbidden in jian-render".to_string(),
            ));
        }
    }

    // 2. Cap total IR expressions <= 2048.
    let mut expr_count = module.global_expressions.len();
    for (_, func) in module.functions.iter() {
        expr_count += func.expressions.len();
    }
    for ep in &module.entry_points {
        expr_count += ep.function.expressions.len();
    }
    if expr_count > MAX_IR_EXPRESSIONS {
        return Err(RenderError::ShaderGuardViolation(format!(
            "IR expression count {expr_count} exceeds cap of {MAX_IR_EXPRESSIONS}"
        )));
    }

    // 3. Reject recursion (DFS over function call graph).
    check_no_recursion(module)?;

    // 4. Reject unbounded loops & enforce compile-time const loop trip count <= 64.
    let mut loop_count = 0usize;
    let mut max_loop_bound = 0u64;
    for (_, func) in module.functions.iter() {
        audit_function_loops(module, func, &mut loop_count, &mut max_loop_bound)?;
    }
    for ep in &module.entry_points {
        audit_function_loops(module, &ep.function, &mut loop_count, &mut max_loop_bound)?;
    }

    Ok(ShaderAuditStats {
        expression_count: expr_count,
        loop_count,
        max_loop_bound,
    })
}

fn check_no_recursion(module: &Module) -> Result<(), RenderError> {
    let mut edges: HashMap<Handle<Function>, Vec<Handle<Function>>> = HashMap::new();
    for (handle, func) in module.functions.iter() {
        let mut callees = Vec::new();
        collect_calls(&func.body, &mut callees);
        edges.insert(handle, callees);
    }

    let mut visiting = HashSet::new();
    let mut visited = HashSet::new();
    for (handle, _) in module.functions.iter() {
        if !visited.contains(&handle) {
            dfs_cycle(handle, &edges, &mut visiting, &mut visited)?;
        }
    }
    Ok(())
}

fn collect_calls(block: &Block, out: &mut Vec<Handle<Function>>) {
    for stmt in block.iter() {
        match stmt {
            Statement::Call { function, .. } => out.push(*function),
            Statement::Block(b) => collect_calls(b, out),
            Statement::If { accept, reject, .. } => {
                collect_calls(accept, out);
                collect_calls(reject, out);
            }
            Statement::Switch { cases, .. } => {
                for case in cases {
                    collect_calls(&case.body, out);
                }
            }
            Statement::Loop {
                body, continuing, ..
            } => {
                collect_calls(body, out);
                collect_calls(continuing, out);
            }
            _ => {}
        }
    }
}

fn dfs_cycle(
    node: Handle<Function>,
    edges: &HashMap<Handle<Function>, Vec<Handle<Function>>>,
    visiting: &mut HashSet<Handle<Function>>,
    visited: &mut HashSet<Handle<Function>>,
) -> Result<(), RenderError> {
    if !visiting.insert(node) {
        return Err(RenderError::ShaderGuardViolation(
            "recursive function call detected".to_string(),
        ));
    }
    if let Some(callees) = edges.get(&node) {
        for &callee in callees {
            if visiting.contains(&callee) {
                return Err(RenderError::ShaderGuardViolation(
                    "recursive function call detected".to_string(),
                ));
            }
            if !visited.contains(&callee) {
                dfs_cycle(callee, edges, visiting, visited)?;
            }
        }
    }
    visiting.remove(&node);
    visited.insert(node);
    Ok(())
}

fn audit_function_loops(
    module: &Module,
    func: &Function,
    loop_count: &mut usize,
    max_loop_bound: &mut u64,
) -> Result<(), RenderError> {
    // Track known constant initializations of local variables (e.g. `var i = 0;`).
    let mut const_inits: HashMap<Handle<naga::LocalVariable>, i64> = HashMap::new();
    for (lh, lv) in func.local_variables.iter() {
        if let Some(init_expr) = lv.init {
            if let Some(val) = eval_const_i64(module, func, init_expr) {
                const_inits.insert(lh, val);
            }
        }
    }
    audit_block_loops(
        module,
        func,
        &func.body,
        &mut const_inits,
        loop_count,
        max_loop_bound,
    )
}

fn audit_block_loops(
    module: &Module,
    func: &Function,
    block: &Block,
    const_inits: &mut HashMap<Handle<naga::LocalVariable>, i64>,
    loop_count: &mut usize,
    max_loop_bound: &mut u64,
) -> Result<(), RenderError> {
    for stmt in block.iter() {
        match stmt {
            Statement::Store { pointer, value } => {
                if let Expression::LocalVariable(lv) = func.expressions[*pointer] {
                    if let Some(val) = eval_const_i64(module, func, *value) {
                        const_inits.insert(lv, val);
                    } else {
                        const_inits.remove(&lv);
                    }
                }
            }
            Statement::Block(b) => {
                audit_block_loops(module, func, b, const_inits, loop_count, max_loop_bound)?;
            }
            Statement::If { accept, reject, .. } => {
                let mut a_inits = const_inits.clone();
                let mut r_inits = const_inits.clone();
                audit_block_loops(
                    module,
                    func,
                    accept,
                    &mut a_inits,
                    loop_count,
                    max_loop_bound,
                )?;
                audit_block_loops(
                    module,
                    func,
                    reject,
                    &mut r_inits,
                    loop_count,
                    max_loop_bound,
                )?;
            }
            Statement::Switch { cases, .. } => {
                for case in cases {
                    let mut c_inits = const_inits.clone();
                    audit_block_loops(
                        module,
                        func,
                        &case.body,
                        &mut c_inits,
                        loop_count,
                        max_loop_bound,
                    )?;
                }
            }
            Statement::Loop {
                body,
                continuing,
                break_if,
            } => {
                *loop_count += 1;
                let bound =
                    verify_bounded_loop(module, func, body, continuing, *break_if, const_inits)?;
                *max_loop_bound = (*max_loop_bound).max(bound);
                let mut nested = const_inits.clone();
                audit_block_loops(module, func, body, &mut nested, loop_count, max_loop_bound)?;
                audit_block_loops(
                    module,
                    func,
                    continuing,
                    &mut nested,
                    loop_count,
                    max_loop_bound,
                )?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// Statically prove that a `Statement::Loop` terminates in `<= 64` compile-time
/// constant iterations. Rejects any infinite loop, `while(true)`, or dynamic bound.
fn verify_bounded_loop(
    module: &Module,
    func: &Function,
    body: &Block,
    continuing: &Block,
    break_if: Option<Handle<Expression>>,
    const_inits: &HashMap<Handle<naga::LocalVariable>, i64>,
) -> Result<u64, RenderError> {
    // 1. Collect all `var = var + step` / `var = var - step` updates in body/continuing.
    let mut steps: HashMap<Handle<naga::LocalVariable>, i64> = HashMap::new();
    collect_const_steps(module, func, continuing, &mut steps);
    collect_const_steps(module, func, body, &mut steps);

    // 2. Collect top-level loop exit conditions (`if (cond) { break; }` or `break_if`).
    let mut exit_conds: Vec<(Handle<Expression>, bool)> = Vec::new();
    if let Some(cond) = break_if {
        exit_conds.push((cond, true));
    }
    for stmt in body.iter() {
        if let Statement::If {
            condition,
            accept,
            reject,
        } = stmt
        {
            if block_breaks_unconditionally(accept) {
                exit_conds.push((*condition, true));
            } else if block_breaks_unconditionally(reject) {
                // `if (keep_going) {} else { break; }` -> WGSL/GLSL lowering of `for (..; keep_going; ..)`
                exit_conds.push((*condition, false));
            }
        }
    }

    for (cond_expr, breaks_when_true) in exit_conds {
        if let Some(iters) = analyze_induction_exit(
            module,
            func,
            cond_expr,
            breaks_when_true,
            const_inits,
            &steps,
        ) {
            if iters <= MAX_CONST_LOOP_ITERATIONS {
                return Ok(iters);
            }
            return Err(RenderError::ShaderGuardViolation(format!(
                "loop iteration bound {iters} exceeds maximum allowed {MAX_CONST_LOOP_ITERATIONS}"
            )));
        }
    }

    Err(RenderError::ShaderGuardViolation(
        "unbounded or non-constant loop rejected (only compile-time constant loops <= 64 iterations are permitted)".to_string(),
    ))
}

fn block_breaks_unconditionally(block: &Block) -> bool {
    block.iter().any(|s| matches!(s, Statement::Break))
}

fn collect_const_steps(
    module: &Module,
    func: &Function,
    block: &Block,
    steps: &mut HashMap<Handle<naga::LocalVariable>, i64>,
) {
    for stmt in block.iter() {
        if let Statement::Store { pointer, value } = stmt {
            if let Expression::LocalVariable(lv) = func.expressions[*pointer] {
                if let Expression::Binary { op, left, right } = func.expressions[*value] {
                    if matches!(op, BinaryOperator::Add | BinaryOperator::Subtract) {
                        let lhs_var = loaded_local_var(func, left);
                        let rhs_const = eval_const_i64(module, func, right);
                        if lhs_var == Some(lv) {
                            if let Some(c) = rhs_const {
                                let delta = if op == BinaryOperator::Add { c } else { -c };
                                if delta != 0 {
                                    steps.insert(lv, delta);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn analyze_induction_exit(
    module: &Module,
    func: &Function,
    cond_expr: Handle<Expression>,
    breaks_when_true: bool,
    const_inits: &HashMap<Handle<naga::LocalVariable>, i64>,
    steps: &HashMap<Handle<naga::LocalVariable>, i64>,
) -> Option<u64> {
    let (expr, breaks_true) = unwrap_logical_not(func, cond_expr, breaks_when_true);
    let Expression::Binary { op, left, right } = func.expressions[expr] else {
        return None;
    };

    // Normalize comparison so induction variable is on the left.
    let (lv, norm_op, bound) = if let (Some(v), Some(c)) = (
        loaded_local_var(func, left),
        eval_const_i64(module, func, right),
    ) {
        (v, op, c)
    } else if let (Some(c), Some(v)) = (
        eval_const_i64(module, func, left),
        loaded_local_var(func, right),
    ) {
        (v, flip_comparison(op)?, c)
    } else {
        return None;
    };

    let init = *const_inits.get(&lv)?;
    let step = *steps.get(&lv)?;
    if step == 0 {
        return None;
    }

    // Convert into "continue while" comparison.
    let continue_op = if breaks_true {
        invert_comparison(norm_op)?
    } else {
        norm_op
    };

    match (continue_op, step > 0) {
        (BinaryOperator::Less, true) => {
            if init >= bound {
                Some(0)
            } else {
                let diff = (bound - init) as u64;
                Some(diff.div_ceil(step as u64))
            }
        }
        (BinaryOperator::LessEqual, true) => {
            if init > bound {
                Some(0)
            } else {
                let diff = (bound - init + 1) as u64;
                Some(diff.div_ceil(step as u64))
            }
        }
        (BinaryOperator::Greater, false) => {
            if init <= bound {
                Some(0)
            } else {
                let diff = (init - bound) as u64;
                Some(diff.div_ceil((-step) as u64))
            }
        }
        (BinaryOperator::GreaterEqual, false) => {
            if init < bound {
                Some(0)
            } else {
                let diff = (init - bound + 1) as u64;
                Some(diff.div_ceil((-step) as u64))
            }
        }
        (BinaryOperator::NotEqual, true) if bound >= init && (bound - init) % step == 0 => {
            Some(((bound - init) / step) as u64)
        }
        (BinaryOperator::NotEqual, false) if init >= bound && (init - bound) % (-step) == 0 => {
            Some(((init - bound) / (-step)) as u64)
        }
        _ => None,
    }
}

fn unwrap_logical_not(
    func: &Function,
    mut expr: Handle<Expression>,
    mut breaks_when_true: bool,
) -> (Handle<Expression>, bool) {
    loop {
        if let Expression::Unary {
            op: naga::UnaryOperator::LogicalNot,
            expr: inner,
        } = func.expressions[expr]
        {
            expr = inner;
            breaks_when_true = !breaks_when_true;
        } else {
            return (expr, breaks_when_true);
        }
    }
}

fn flip_comparison(op: BinaryOperator) -> Option<BinaryOperator> {
    Some(match op {
        BinaryOperator::Less => BinaryOperator::Greater,
        BinaryOperator::LessEqual => BinaryOperator::GreaterEqual,
        BinaryOperator::Greater => BinaryOperator::Less,
        BinaryOperator::GreaterEqual => BinaryOperator::LessEqual,
        BinaryOperator::Equal => BinaryOperator::Equal,
        BinaryOperator::NotEqual => BinaryOperator::NotEqual,
        _ => return None,
    })
}

fn invert_comparison(op: BinaryOperator) -> Option<BinaryOperator> {
    Some(match op {
        BinaryOperator::Less => BinaryOperator::GreaterEqual,
        BinaryOperator::LessEqual => BinaryOperator::Greater,
        BinaryOperator::Greater => BinaryOperator::LessEqual,
        BinaryOperator::GreaterEqual => BinaryOperator::Less,
        BinaryOperator::Equal => BinaryOperator::NotEqual,
        BinaryOperator::NotEqual => BinaryOperator::Equal,
        _ => return None,
    })
}

fn loaded_local_var(
    func: &Function,
    expr: Handle<Expression>,
) -> Option<Handle<naga::LocalVariable>> {
    match func.expressions[expr] {
        Expression::Load { pointer } => match func.expressions[pointer] {
            Expression::LocalVariable(lv) => Some(lv),
            _ => None,
        },
        Expression::As { expr: inner, .. } => loaded_local_var(func, inner),
        _ => None,
    }
}

fn eval_const_i64(module: &Module, func: &Function, expr: Handle<Expression>) -> Option<i64> {
    match func.expressions[expr] {
        Expression::Literal(lit) => literal_to_i64(lit),
        Expression::Constant(ch) => {
            let init = module.constants[ch].init;
            eval_global_const_i64(module, init)
        }
        Expression::Unary {
            op: naga::UnaryOperator::Negate,
            expr: inner,
        } => eval_const_i64(module, func, inner).map(|v| -v),
        Expression::As { expr: inner, .. } => eval_const_i64(module, func, inner),
        _ => None,
    }
}

fn eval_global_const_i64(module: &Module, expr: Handle<Expression>) -> Option<i64> {
    match module.global_expressions[expr] {
        Expression::Literal(lit) => literal_to_i64(lit),
        Expression::Unary {
            op: naga::UnaryOperator::Negate,
            expr: inner,
        } => eval_global_const_i64(module, inner).map(|v| -v),
        _ => None,
    }
}

fn literal_to_i64(lit: Literal) -> Option<i64> {
    match lit {
        Literal::I32(v) => Some(i64::from(v)),
        Literal::U32(v) => Some(i64::from(v)),
        Literal::I64(v) => Some(v),
        Literal::AbstractInt(v) => Some(v),
        Literal::F32(v) if v.fract() == 0.0 && v.is_finite() => Some(v as i64),
        Literal::AbstractFloat(v) if v.fract() == 0.0 && v.is_finite() => Some(v as i64),
        _ => None,
    }
}
