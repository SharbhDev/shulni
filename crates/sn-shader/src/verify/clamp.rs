//! Fast-math-safe IEEE-754 finite-value clamp epilogue for `layer0_bg_v1` fragment outputs.

use naga::{
    BinaryOperator, Binding, Block, Expression, Function, Handle, Literal, MathFunction, Module,
    Scalar, ScalarKind, ShaderStage, Span, Statement, Type, TypeInner, VectorSize,
};

const F32_EXP_MASK: u32 = 0x7F80_0000;

pub(crate) fn inject_finite_clamp_epilogue(module: &mut Module) {
    let mut ep_results: Vec<(usize, Handle<Type>)> = Vec::new();
    for (idx, ep) in module.entry_points.iter().enumerate() {
        if ep.stage == ShaderStage::Fragment
            && let Some(res) = &ep.function.result
        {
            ep_results.push((idx, res.ty));
        }
    }

    for (ep_idx, result_ty) in ep_results {
        let mut body = std::mem::take(&mut module.entry_points[ep_idx].function.body);
        let mut func = std::mem::take(&mut module.entry_points[ep_idx].function);
        let types_snapshot = module.types.clone();
        rewrite_returns_in_block(
            &mut body,
            &mut func,
            &mut module.types,
            &types_snapshot,
            result_ty,
        );
        func.body = body;
        module.entry_points[ep_idx].function = func;
    }
}

fn rewrite_returns_in_block(
    block: &mut Block,
    func: &mut Function,
    types: &mut naga::UniqueArena<Type>,
    snapshot: &naga::UniqueArena<Type>,
    result_ty: Handle<Type>,
) {
    let old = std::mem::take(block);
    for (mut stmt, span) in old.span_into_iter() {
        match &mut stmt {
            Statement::Return { value: Some(val) } => {
                if let Some(clamped) = build_clamped_return(func, types, snapshot, result_ty, *val)
                {
                    if let Some((es, es_span)) = clamped.emit_stmt {
                        block.push(es, es_span);
                    }
                    *val = clamped.value;
                }
                block.push(stmt, span);
            }
            Statement::Block(inner) => {
                rewrite_returns_in_block(inner, func, types, snapshot, result_ty);
                block.push(stmt, span);
            }
            Statement::If { accept, reject, .. } => {
                rewrite_returns_in_block(accept, func, types, snapshot, result_ty);
                rewrite_returns_in_block(reject, func, types, snapshot, result_ty);
                block.push(stmt, span);
            }
            Statement::Switch { cases, .. } => {
                for case in cases {
                    rewrite_returns_in_block(&mut case.body, func, types, snapshot, result_ty);
                }
                block.push(stmt, span);
            }
            Statement::Loop { body, .. } => {
                rewrite_returns_in_block(body, func, types, snapshot, result_ty);
                block.push(stmt, span);
            }
            _ => block.push(stmt, span),
        }
    }
}

struct ClampedReturn {
    emit_stmt: Option<(Statement, Span)>,
    value: Handle<Expression>,
}

fn build_clamped_return(
    func: &mut Function,
    types: &mut naga::UniqueArena<Type>,
    snapshot: &naga::UniqueArena<Type>,
    result_ty: Handle<Type>,
    val: Handle<Expression>,
) -> Option<ClampedReturn> {
    match &snapshot[result_ty].inner {
        TypeInner::Scalar(s) if s.kind == ScalarKind::Float && s.width == 4 => {
            let u_ty = insert_u32_ty(types, None);
            let lits = append_clamp_literals(func);
            let mut emitter = naga::proc::Emitter::default();
            emitter.start(&func.expressions);
            let clamped = emit_clamp_expr(func, val, None, u_ty, lits);
            Some(ClampedReturn {
                emit_stmt: emitter.finish(&func.expressions),
                value: clamped,
            })
        }
        TypeInner::Vector { size, scalar }
            if scalar.kind == ScalarKind::Float && scalar.width == 4 =>
        {
            let u_ty = insert_u32_ty(types, Some(*size));
            let lits = append_clamp_literals(func);
            let mut emitter = naga::proc::Emitter::default();
            emitter.start(&func.expressions);
            let clamped = emit_clamp_expr(func, val, Some(*size), u_ty, lits);
            Some(ClampedReturn {
                emit_stmt: emitter.finish(&func.expressions),
                value: clamped,
            })
        }
        TypeInner::Struct { members, .. } => {
            let has_loc_float = members.iter().any(|m| {
                matches!(m.binding, Some(Binding::Location { .. }))
                    && is_f32_or_vec_f32(&snapshot[m.ty].inner)
            });
            if !has_loc_float {
                return None;
            }
            let lits = append_clamp_literals(func);
            let mut emitter = naga::proc::Emitter::default();
            emitter.start(&func.expressions);
            let mut components = Vec::with_capacity(members.len());
            for (idx, member) in members.iter().enumerate() {
                let idx_u32 = u32::try_from(idx).unwrap_or(0);
                let field = func.expressions.append(
                    Expression::AccessIndex {
                        base: val,
                        index: idx_u32,
                    },
                    Span::UNDEFINED,
                );
                let is_loc = matches!(member.binding, Some(Binding::Location { .. }));
                let comp = if is_loc {
                    match snapshot[member.ty].inner {
                        TypeInner::Scalar(s) if s.kind == ScalarKind::Float && s.width == 4 => {
                            let u_ty = insert_u32_ty(types, None);
                            emit_clamp_expr(func, field, None, u_ty, lits)
                        }
                        TypeInner::Vector { size, scalar }
                            if scalar.kind == ScalarKind::Float && scalar.width == 4 =>
                        {
                            let u_ty = insert_u32_ty(types, Some(size));
                            emit_clamp_expr(func, field, Some(size), u_ty, lits)
                        }
                        _ => field,
                    }
                } else {
                    field
                };
                components.push(comp);
            }
            let composed = func.expressions.append(
                Expression::Compose {
                    ty: result_ty,
                    components,
                },
                Span::UNDEFINED,
            );
            Some(ClampedReturn {
                emit_stmt: emitter.finish(&func.expressions),
                value: composed,
            })
        }
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct ClampLits {
    zero_f: Handle<Expression>,
    one_f: Handle<Expression>,
    exp_mask_u: Handle<Expression>,
}

fn append_clamp_literals(func: &mut Function) -> ClampLits {
    let zero_f = func
        .expressions
        .append(Expression::Literal(Literal::F32(0.0)), Span::UNDEFINED);
    let one_f = func
        .expressions
        .append(Expression::Literal(Literal::F32(1.0)), Span::UNDEFINED);
    let exp_mask_u = func.expressions.append(
        Expression::Literal(Literal::U32(F32_EXP_MASK)),
        Span::UNDEFINED,
    );
    ClampLits {
        zero_f,
        one_f,
        exp_mask_u,
    }
}

fn insert_u32_ty(
    types: &mut naga::UniqueArena<Type>,
    vec_size: Option<VectorSize>,
) -> Handle<Type> {
    let inner = match vec_size {
        Some(size) => TypeInner::Vector {
            size,
            scalar: Scalar::U32,
        },
        None => TypeInner::Scalar(Scalar::U32),
    };
    types.insert(Type { name: None, inner }, Span::UNDEFINED)
}

fn is_f32_or_vec_f32(inner: &TypeInner) -> bool {
    matches!(
        inner,
        TypeInner::Scalar(s) if s.kind == ScalarKind::Float && s.width == 4
    ) || matches!(
        inner,
        TypeInner::Vector { scalar, .. } if scalar.kind == ScalarKind::Float && scalar.width == 4
    )
}

/// Emits exact IEEE-754 bit-pattern finiteness check:
/// `clamp(select(0.0, val, (bitcast<u32>(val) & 0x7F800000u) != 0x7F800000u), 0.0, 1.0)`.
fn emit_clamp_expr(
    func: &mut Function,
    val: Handle<Expression>,
    vec_size: Option<VectorSize>,
    u_ty: Handle<Type>,
    lits: ClampLits,
) -> Handle<Expression> {
    let (zero, one, mask) = if let Some(size) = vec_size {
        (
            func.expressions.append(
                Expression::Splat {
                    size,
                    value: lits.zero_f,
                },
                Span::UNDEFINED,
            ),
            func.expressions.append(
                Expression::Splat {
                    size,
                    value: lits.one_f,
                },
                Span::UNDEFINED,
            ),
            func.expressions.append(
                Expression::Splat {
                    size,
                    value: lits.exp_mask_u,
                },
                Span::UNDEFINED,
            ),
        )
    } else {
        (lits.zero_f, lits.one_f, lits.exp_mask_u)
    };
    let bits = func.expressions.append(
        Expression::Bitcast {
            expr: val,
            ty: u_ty,
        },
        Span::UNDEFINED,
    );
    let masked = func.expressions.append(
        Expression::Binary {
            op: BinaryOperator::And,
            left: bits,
            right: mask,
        },
        Span::UNDEFINED,
    );
    let is_finite = func.expressions.append(
        Expression::Binary {
            op: BinaryOperator::NotEqual,
            left: masked,
            right: mask,
        },
        Span::UNDEFINED,
    );
    let safe_val = func.expressions.append(
        Expression::Select {
            condition: is_finite,
            accept: val,
            reject: zero,
        },
        Span::UNDEFINED,
    );
    func.expressions.append(
        Expression::Math {
            fun: MathFunction::Clamp,
            arg: safe_val,
            arg1: Some(zero),
            arg2: Some(one),
            arg3: None,
        },
        Span::UNDEFINED,
    )
}
