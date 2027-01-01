//! Direct `naga::Module` static safety, resource, loop, and cost verifier.

mod clamp;
mod cost;
mod loops;

use std::time::{Duration, Instant};

use naga::{
    AddressSpace, ArraySize, Expression, Function, Handle, ImageClass, Module, Scalar, ScalarKind,
    ShaderStage, Type, TypeInner,
};

use crate::types::{
    CostReceipt, DiagnosticCode, MAX_LOCAL_BYTES, MAX_NESTING_DEPTH, MAX_SOURCE_BYTES,
    MAX_UNIFORM_BYTES, ProfileTier, ShaderDiagnostic, ShaderError, UniformField,
};

/// Verified `naga::Module`, validation info, reflected uniforms, and cost receipt.
#[derive(Debug)]
pub struct VerifiedShader {
    /// Verified (and for `layer0_bg_v1`, finite-clamped) module.
    pub module: Module,
    /// Validation metadata matching `module`.
    pub info: naga::valid::ModuleInfo,
    /// Reflected uniform buffer fields.
    pub uniforms: Vec<UniformField>,
    /// Verified static cost metrics.
    pub cost_receipt: CostReceipt,
}

#[derive(Clone, Copy)]
pub(crate) struct Deadline<'a> {
    file: &'a str,
    budget_ms: u32,
    at: Instant,
}

impl<'a> Deadline<'a> {
    fn new(file: &'a str, budget_ms: u32) -> Result<Self, ShaderError> {
        if budget_ms == 0 {
            return Err(ShaderError::timeout(file, budget_ms));
        }
        let at = Instant::now()
            .checked_add(Duration::from_millis(u64::from(budget_ms)))
            .ok_or_else(|| ShaderError::timeout(file, budget_ms))?;
        Ok(Self {
            file,
            budget_ms,
            at,
        })
    }

    pub(crate) fn check(&self) -> Result<(), ShaderError> {
        if Instant::now() >= self.at {
            return Err(ShaderError::timeout(self.file, self.budget_ms));
        }
        Ok(())
    }
}

/// Runs pre-checks, WGSL parsing, static safety checks, cost checks,
/// finite-clamp epilogue insertion for `layer0_bg_v1`, and a single `naga` validation pass.
pub fn verify_source(
    file: &str,
    source: &str,
    profile: ProfileTier,
    timeout_ms: u32,
) -> Result<VerifiedShader, ShaderError> {
    let deadline = Deadline::new(file, timeout_ms)?;
    precheck_source(file, source, &deadline)?;
    deadline.check()?;

    let mut module = parse_wgsl(file, source)?;
    deadline.check()?;

    check_entry_points_and_params(file, &module)?;
    let (uniforms, uniform_bytes, private_bytes) =
        check_globals_and_types(file, &module, profile, &deadline)?;
    let local_bytes = check_local_variables(file, &module, private_bytes, &deadline)?;

    let topo_order = cost::tarjan_scc_order(file, &module, &deadline)?;
    let cost_receipt = cost::verify_costs(
        file,
        &module,
        profile,
        &topo_order,
        source.len(),
        uniform_bytes,
        local_bytes,
        &deadline,
    )?;

    if profile == ProfileTier::Layer0BgV1 {
        clamp::inject_finite_clamp_epilogue(&mut module);
    }
    deadline.check()?;
    let info = validate_module(file, &module)?;

    Ok(VerifiedShader {
        module,
        info,
        uniforms,
        cost_receipt,
    })
}

fn precheck_source(file: &str, source: &str, deadline: &Deadline<'_>) -> Result<(), ShaderError> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(ShaderError::verify(ShaderDiagnostic::bounded(
            file,
            1,
            1,
            DiagnosticCode::Size,
            MAX_SOURCE_BYTES as u64,
            source.len() as u64,
            "source exceeds maximum byte limit",
        )));
    }

    let mut line: u32 = 1;
    let mut col: u32 = 1;
    let mut total_chars: usize = 0;
    let mut bracket_depth: usize = 0;
    let mut angle_depth: usize = 0;
    let mut in_line_comment = false;
    let mut block_comment_depth: usize = 0;
    let mut prev_char: Option<char> = None;
    let mut chars = source.chars().peekable();

    while let Some(ch) = chars.next() {
        if total_chars & 0xff == 0 {
            deadline.check()?;
        }
        total_chars = total_chars.saturating_add(1);

        if is_wgsl_line_ending(ch) {
            in_line_comment = false;
            if !(ch == '\n' && prev_char == Some('\r')) {
                line = line.saturating_add(1);
                col = 1;
            }
            if is_disallowed_control(ch, true) {
                return Err(ShaderError::verify(ShaderDiagnostic::simple(
                    file,
                    line,
                    col,
                    DiagnosticCode::Bidi,
                    "invisible or line-separator control character is forbidden",
                )));
            }
            prev_char = Some(ch);
            continue;
        }

        if is_disallowed_control(ch, in_line_comment) {
            return Err(ShaderError::verify(ShaderDiagnostic::simple(
                file,
                line,
                col,
                DiagnosticCode::Bidi,
                "invisible Unicode bidirectional or control character is forbidden",
            )));
        }

        if in_line_comment {
            col = col.saturating_add(1);
            prev_char = Some(ch);
            continue;
        }

        if block_comment_depth > 0 {
            if ch == '/' && chars.peek() == Some(&'*') {
                chars.next();
                block_comment_depth = block_comment_depth.saturating_add(1);
                if block_comment_depth > MAX_NESTING_DEPTH {
                    return Err(depth_err(
                        file,
                        line,
                        col,
                        block_comment_depth,
                        "block comment nesting exceeds limit",
                    ));
                }
                col = col.saturating_add(2);
            } else if ch == '*' && chars.peek() == Some(&'/') {
                chars.next();
                block_comment_depth -= 1;
                col = col.saturating_add(2);
            } else {
                col = col.saturating_add(1);
            }
            prev_char = Some(ch);
            continue;
        }

        if ch == '/' && chars.peek() == Some(&'/') {
            chars.next();
            in_line_comment = true;
            col = col.saturating_add(2);
            prev_char = Some('/');
            continue;
        }
        if ch == '/' && chars.peek() == Some(&'*') {
            chars.next();
            block_comment_depth = 1;
            col = col.saturating_add(2);
            prev_char = Some('*');
            continue;
        }

        match ch {
            '(' | '[' | '{' => {
                bracket_depth = bracket_depth.saturating_add(1);
                if bracket_depth > MAX_NESTING_DEPTH {
                    return Err(depth_err(
                        file,
                        line,
                        col,
                        bracket_depth,
                        "bracket nesting exceeds limit",
                    ));
                }
            }
            ')' | ']' | '}' => {
                bracket_depth = bracket_depth.saturating_sub(1);
                if ch == '}' || ch == ')' {
                    angle_depth = 0;
                }
            }
            ';' => {
                angle_depth = 0;
            }
            '<' => {
                let next = chars.peek().copied();
                if matches!(next, Some('<' | '=')) {
                    chars.next();
                    col = col.saturating_add(1);
                } else {
                    angle_depth = angle_depth.saturating_add(1);
                    if angle_depth > MAX_NESTING_DEPTH {
                        return Err(depth_err(
                            file,
                            line,
                            col,
                            angle_depth,
                            "angle-bracket nesting exceeds limit",
                        ));
                    }
                }
            }
            '>' => {
                let next = chars.peek().copied();
                if prev_char == Some('-') {
                    // Return arrow `->`, not closing generic bracket.
                } else if next == Some('=') {
                    chars.next();
                    col = col.saturating_add(1);
                } else {
                    angle_depth = angle_depth.saturating_sub(1);
                }
            }
            _ => {}
        }
        col = col.saturating_add(1);
        prev_char = Some(ch);
    }

    Ok(())
}

fn depth_err(file: &str, line: u32, col: u32, actual: usize, message: &str) -> ShaderError {
    ShaderError::verify(ShaderDiagnostic::bounded(
        file,
        line,
        col,
        DiagnosticCode::Depth,
        MAX_NESTING_DEPTH as u64,
        actual as u64,
        message,
    ))
}

const fn is_wgsl_line_ending(ch: char) -> bool {
    matches!(
        ch,
        '\r' | '\n' | '\u{000B}' | '\u{000C}' | '\u{0085}' | '\u{2028}' | '\u{2029}'
    )
}

const fn is_disallowed_control(ch: char, in_line_comment: bool) -> bool {
    if matches!(ch, '\t' | '\n' | '\r') {
        return false;
    }
    if matches!(ch, '\u{000B}' | '\u{000C}') {
        return !in_line_comment;
    }
    crate::types::is_disallowed_unicode(ch)
}

fn parse_wgsl(file: &str, source: &str) -> Result<Module, ShaderError> {
    naga::front::wgsl::parse_str(source).map_err(|err| {
        let (line, col) = err
            .location(source)
            .map_or((1, 1), |loc| (loc.line_number, loc.line_position));
        let message = err.message();
        let code = if message.contains("is recursive") {
            DiagnosticCode::Recursion
        } else {
            DiagnosticCode::Parse
        };
        ShaderError::verify(ShaderDiagnostic::simple(
            file,
            line,
            col,
            code,
            message.to_owned(),
        ))
    })
}

fn validate_module(file: &str, module: &Module) -> Result<naga::valid::ModuleInfo, ShaderError> {
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::default(),
    );
    validator.validate(module).map_err(|err| {
        ShaderError::verify(ShaderDiagnostic::simple(
            file,
            1,
            1,
            DiagnosticCode::Parse,
            format!("naga validation failed: {err}"),
        ))
    })
}

fn check_entry_points_and_params(file: &str, module: &Module) -> Result<(), ShaderError> {
    if module.entry_points.is_empty() {
        return Err(ShaderError::verify(ShaderDiagnostic::simple(
            file,
            1,
            1,
            DiagnosticCode::Resource,
            "module must define at least one graphics entry point",
        )));
    }
    for ep in &module.entry_points {
        match ep.stage {
            ShaderStage::Vertex | ShaderStage::Fragment => {}
            other => {
                return Err(ShaderError::verify(ShaderDiagnostic::simple(
                    file,
                    1,
                    1,
                    DiagnosticCode::Resource,
                    format!(
                        "disallowed shader stage {other:?} on entry point '{}'",
                        ep.name
                    ),
                )));
            }
        }
        check_function_params(file, module, &ep.function)?;
    }
    for (_, func) in module.functions.iter() {
        check_function_params(file, module, func)?;
    }
    Ok(())
}

fn check_function_params(file: &str, module: &Module, func: &Function) -> Result<(), ShaderError> {
    for arg in &func.arguments {
        match module.types[arg.ty].inner {
            TypeInner::Pointer { .. } | TypeInner::ValuePointer { .. } => {
                let fn_name = func.name.as_deref().unwrap_or("<entry>");
                return Err(ShaderError::verify(ShaderDiagnostic::simple(
                    file,
                    1,
                    1,
                    DiagnosticCode::Resource,
                    format!("pointer parameter is forbidden in function '{fn_name}'"),
                )));
            }
            _ => {}
        }
    }
    Ok(())
}

fn check_globals_and_types(
    file: &str,
    module: &Module,
    profile: ProfileTier,
    deadline: &Deadline<'_>,
) -> Result<(Vec<UniformField>, u32, u32), ShaderError> {
    if !module.overrides.is_empty() {
        return Err(ShaderError::verify(ShaderDiagnostic::simple(
            file,
            1,
            1,
            DiagnosticCode::Resource,
            "pipeline-overridable 'override' declarations are forbidden",
        )));
    }
    for (_, ty) in module.types.iter() {
        deadline.check()?;
        match ty.inner {
            TypeInner::Atomic(_)
            | TypeInner::RayQuery { .. }
            | TypeInner::HitObject
            | TypeInner::CooperativeMatrix { .. }
            | TypeInner::AccelerationStructure { .. }
            | TypeInner::BindingArray { .. } => {
                return Err(ShaderError::verify(ShaderDiagnostic::simple(
                    file,
                    1,
                    1,
                    DiagnosticCode::Resource,
                    format!("disallowed WGSL type in module: {:?}", ty.inner),
                )));
            }
            _ => {}
        }
    }

    let mut uniforms = Vec::new();
    let mut uniform_bytes: u32 = 0;
    let mut private_bytes: u32 = 0;

    for (_, gv) in module.global_variables.iter() {
        deadline.check()?;
        let gv_name = gv.name.as_deref().unwrap_or("<unnamed>");
        match gv.space {
            AddressSpace::Uniform => {
                let bytes = type_size_bytes(module, gv.ty);
                collect_uniform_fields(module, gv_name, gv.ty, 0, &mut uniforms);
                uniform_bytes = uniform_bytes.saturating_add(bytes);
                if uniform_bytes > MAX_UNIFORM_BYTES {
                    return Err(ShaderError::verify(ShaderDiagnostic::bounded(
                        file,
                        1,
                        1,
                        DiagnosticCode::Uniform,
                        u64::from(MAX_UNIFORM_BYTES),
                        u64::from(uniform_bytes),
                        "uniform buffer exceeds byte limit",
                    )));
                }
            }
            AddressSpace::Private => {
                private_bytes = private_bytes.saturating_add(type_size_bytes(module, gv.ty));
            }
            AddressSpace::Handle => {
                check_handle_resource(file, module, gv.ty, gv_name, profile)?;
            }
            AddressSpace::WorkGroup
            | AddressSpace::Storage { .. }
            | AddressSpace::Immediate
            | AddressSpace::TaskPayload
            | AddressSpace::RayPayload
            | AddressSpace::IncomingRayPayload => {
                return Err(ShaderError::verify(ShaderDiagnostic::simple(
                    file,
                    1,
                    1,
                    DiagnosticCode::Resource,
                    format!(
                        "disallowed address space {:?} on global '{gv_name}'",
                        gv.space
                    ),
                )));
            }
            AddressSpace::Function => {}
        }
    }

    Ok((uniforms, uniform_bytes, private_bytes))
}

fn check_handle_resource(
    file: &str,
    module: &Module,
    ty_handle: Handle<Type>,
    gv_name: &str,
    profile: ProfileTier,
) -> Result<(), ShaderError> {
    let ty = &module.types[ty_handle];
    match profile {
        ProfileTier::Layer0BgV1 => Err(ShaderError::verify(ShaderDiagnostic::simple(
            file,
            1,
            1,
            DiagnosticCode::Resource,
            format!("handle resource '{gv_name}' is forbidden in layer0_bg_v1"),
        ))),
        ProfileTier::BuiltinPostFxV1 => match ty.inner {
            TypeInner::Image {
                class: ImageClass::Sampled { .. } | ImageClass::Depth { .. },
                ..
            }
            | TypeInner::Sampler { .. } => Ok(()),
            _ => Err(ShaderError::verify(ShaderDiagnostic::simple(
                file,
                1,
                1,
                DiagnosticCode::Resource,
                format!("disallowed handle type on '{gv_name}' in builtin_post_fx_v1"),
            ))),
        },
    }
}

fn check_local_variables(
    file: &str,
    module: &Module,
    private_bytes: u32,
    deadline: &Deadline<'_>,
) -> Result<u32, ShaderError> {
    let mut total = private_bytes;
    for (_, func) in module.functions.iter() {
        total = accumulate_function_bytes(module, func, total, deadline)?;
    }
    for ep in &module.entry_points {
        total = accumulate_function_bytes(module, &ep.function, total, deadline)?;
    }
    if total > MAX_LOCAL_BYTES {
        return Err(ShaderError::verify(ShaderDiagnostic::bounded(
            file,
            1,
            1,
            DiagnosticCode::Local,
            u64::from(MAX_LOCAL_BYTES),
            u64::from(total),
            "local and private memory exceeds byte limit",
        )));
    }
    Ok(total)
}

fn accumulate_function_bytes(
    module: &Module,
    func: &Function,
    mut total: u32,
    deadline: &Deadline<'_>,
) -> Result<u32, ShaderError> {
    deadline.check()?;
    for (_, lv) in func.local_variables.iter() {
        total = total.saturating_add(type_size_bytes(module, lv.ty));
    }
    for arg in &func.arguments {
        total = total.saturating_add(type_size_bytes(module, arg.ty));
    }
    if let Some(res) = &func.result {
        total = total.saturating_add(type_size_bytes(module, res.ty));
    }
    for (_, expr) in func.expressions.iter() {
        let ty_opt = match expr {
            Expression::ZeroValue(ty) | Expression::Compose { ty, .. } => {
                match module.types[*ty].inner {
                    TypeInner::Array { .. } | TypeInner::Struct { .. } => Some(*ty),
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(ty) = ty_opt {
            total = total.saturating_add(type_size_bytes(module, ty));
        }
    }
    Ok(total)
}

fn collect_uniform_fields(
    module: &Module,
    prefix: &str,
    ty_handle: Handle<Type>,
    base_offset: u32,
    out: &mut Vec<UniformField>,
) {
    match &module.types[ty_handle].inner {
        TypeInner::Struct { members, .. } => {
            for member in members {
                let name = member.name.as_deref().unwrap_or("<field>").to_owned();
                out.push(UniformField {
                    name,
                    ty: format_wgsl_type(module, member.ty),
                    offset_bytes: base_offset.saturating_add(member.offset),
                });
            }
        }
        _ => {
            out.push(UniformField {
                name: prefix.to_owned(),
                ty: format_wgsl_type(module, ty_handle),
                offset_bytes: base_offset,
            });
        }
    }
}

fn type_size_bytes(module: &Module, ty_handle: Handle<Type>) -> u32 {
    match &module.types[ty_handle].inner {
        TypeInner::Scalar(scalar) => u32::from(scalar.width),
        TypeInner::Vector { size, scalar } => {
            (*size as u32).saturating_mul(u32::from(scalar.width))
        }
        TypeInner::Matrix {
            columns,
            rows,
            scalar,
        } => {
            let row_count = *rows as u32;
            let aligned_rows = if row_count == 3 { 4 } else { row_count };
            (*columns as u32)
                .saturating_mul(aligned_rows)
                .saturating_mul(u32::from(scalar.width))
        }
        TypeInner::Array {
            size: ArraySize::Constant(n),
            stride,
            ..
        } => n.get().saturating_mul(*stride),
        TypeInner::Struct { span, .. } => *span,
        TypeInner::Atomic(scalar) => u32::from(scalar.width),
        _ => 0,
    }
}

fn format_wgsl_type(module: &Module, ty_handle: Handle<Type>) -> String {
    let ty = &module.types[ty_handle];
    match &ty.inner {
        TypeInner::Scalar(s) => format_scalar(*s).to_owned(),
        TypeInner::Vector { size, scalar } => {
            format!("vec{}<{}>", *size as u32, format_scalar(*scalar))
        }
        TypeInner::Matrix {
            columns,
            rows,
            scalar,
        } => format!(
            "mat{}x{}<{}>",
            *columns as u32,
            *rows as u32,
            format_scalar(*scalar)
        ),
        TypeInner::Array { base, size, .. } => {
            let inner = format_wgsl_type(module, *base);
            match size {
                ArraySize::Constant(n) => format!("array<{inner}, {}>", n.get()),
                ArraySize::Pending(_) | ArraySize::Dynamic => format!("array<{inner}>"),
            }
        }
        TypeInner::Struct { .. } => ty.name.clone().unwrap_or_else(|| "struct".to_owned()),
        _ => "opaque".to_owned(),
    }
}

const fn format_scalar(s: Scalar) -> &'static str {
    match (s.kind, s.width) {
        (ScalarKind::Float, 2) => "f16",
        (ScalarKind::Float, 4) => "f32",
        (ScalarKind::Float, 8) => "f64",
        (ScalarKind::Sint, 4) => "i32",
        (ScalarKind::Uint, 4) => "u32",
        (ScalarKind::Bool, _) => "bool",
        _ => "scalar",
    }
}
