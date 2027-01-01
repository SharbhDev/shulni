//! Constant-bounded `for`-loop trip-count verification over `naga::Module`.

use std::collections::HashMap;

use naga::{
    BinaryOperator, Block, Expression, Function, Handle, Literal, LocalVariable, Module,
    ScalarKind, Statement, TypeInner, UnaryOperator,
};

use crate::types::{DiagnosticCode, MAX_LOOP_TRIP, ShaderDiagnostic, ShaderError};

pub(crate) fn analyze_for_loop(
    file: &str,
    module: &Module,
    func: &Function,
    const_locals: &HashMap<Handle<LocalVariable>, i128>,
    body: &Block,
    continuing: &Block,
) -> Result<(u32, usize), ShaderError> {
    let reject = |msg: &str| {
        Err(ShaderError::verify(ShaderDiagnostic::simple(
            file,
            1,
            1,
            DiagnosticCode::Loop,
            msg,
        )))
    };

    let Some(guard_idx) = body.iter().position(|s| matches!(s, Statement::If { .. })) else {
        return reject("loop lacks provable constant bound guard");
    };
    // Only `Emit` statements may appear before the guard condition check.
    for stmt in &body[..guard_idx] {
        if !matches!(stmt, Statement::Emit(_)) {
            return reject("non-emit statement before loop guard is forbidden");
        }
    }

    let Statement::If {
        condition,
        accept,
        reject: else_block,
    } = &body[guard_idx]
    else {
        return reject("loop lacks constant bound guard");
    };

    let is_break_block = |b: &Block| b.len() == 1 && matches!(b[0], Statement::Break);
    if !accept.is_empty() || !is_break_block(else_block) {
        return reject("loop guard must match standard for-loop condition");
    }

    let Some((counter_var, op, bound)) = extract_loop_bound(module, func, *condition) else {
        return reject("loop bound is not a constant integer comparison on a local counter");
    };
    let Some((min_val, max_val)) = counter_domain(module, func, counter_var) else {
        return reject("loop counter must be i32 or u32 scalar");
    };
    let Some(&start) = const_locals.get(&counter_var) else {
        return reject("loop counter lacks provable constant initial value");
    };
    if start < min_val || start > max_val || bound < min_val || bound > max_val {
        return reject("loop start or bound falls outside counter 32-bit range");
    }
    let Some(delta) = extract_loop_step(module, func, continuing, counter_var) else {
        return reject("loop continuing block lacks constant step on counter");
    };
    if counter_mutated_in_slice(&body[guard_idx + 1..], func, counter_var) {
        return reject("loop counter must not be modified or aliased inside loop body");
    }

    let Some(trip) = compute_trip_count_no_wrap(start, op, bound, delta, min_val, max_val) else {
        return reject("loop step wraps 32-bit counter or does not terminate at constant bound");
    };
    if trip == 0 {
        return reject("zero-trip loop is forbidden");
    }
    if trip > i128::from(MAX_LOOP_TRIP) {
        return Err(ShaderError::verify(ShaderDiagnostic::bounded(
            file,
            1,
            1,
            DiagnosticCode::Loop,
            u64::from(MAX_LOOP_TRIP),
            u64::try_from(trip).unwrap_or(u64::MAX),
            "constant loop trip count exceeds limit",
        )));
    }

    let trip_u32 = u32::try_from(trip).map_err(|_| {
        ShaderError::verify(ShaderDiagnostic::simple(
            file,
            1,
            1,
            DiagnosticCode::Loop,
            "loop trip count conversion overflow",
        ))
    })?;
    Ok((trip_u32, guard_idx))
}

pub(crate) fn reject_local_pointer_args(
    file: &str,
    func: &Function,
    arguments: &[Handle<Expression>],
) -> Result<(), ShaderError> {
    for &arg in arguments {
        if expr_roots_at_local_var(func, arg, 0) {
            return Err(ShaderError::verify(ShaderDiagnostic::simple(
                file,
                1,
                1,
                DiagnosticCode::Loop,
                "passing local-variable pointer to function call is forbidden",
            )));
        }
    }
    Ok(())
}

fn expr_roots_at_local_var(func: &Function, expr: Handle<Expression>, depth: u8) -> bool {
    if depth > 16 {
        return true;
    }
    match func.expressions[expr] {
        Expression::LocalVariable(_) => true,
        Expression::Access { base, .. } | Expression::AccessIndex { base, .. } => {
            expr_roots_at_local_var(func, base, depth + 1)
        }
        _ => false,
    }
}

pub(crate) fn root_local_var(
    func: &Function,
    expr: Handle<Expression>,
) -> Option<Handle<LocalVariable>> {
    root_local_var_inner(func, expr, 0)
}

fn root_local_var_inner(
    func: &Function,
    expr: Handle<Expression>,
    depth: u8,
) -> Option<Handle<LocalVariable>> {
    if depth > 16 {
        return None;
    }
    match func.expressions[expr] {
        Expression::LocalVariable(lv) => Some(lv),
        Expression::Access { base, .. } | Expression::AccessIndex { base, .. } => {
            root_local_var_inner(func, base, depth + 1)
        }
        _ => None,
    }
}

fn store_may_mutate_counter(
    func: &Function,
    pointer: Handle<Expression>,
    counter: Handle<LocalVariable>,
) -> bool {
    match root_local_var(func, pointer) {
        Some(lv) => lv == counter,
        None => expr_roots_at_local_var(func, pointer, 0),
    }
}

fn counter_domain(
    module: &Module,
    func: &Function,
    counter_var: Handle<LocalVariable>,
) -> Option<(i128, i128)> {
    let ty = func.local_variables[counter_var].ty;
    match module.types[ty].inner {
        TypeInner::Scalar(s) if s.width == 4 && s.kind == ScalarKind::Sint => {
            Some((i128::from(i32::MIN), i128::from(i32::MAX)))
        }
        TypeInner::Scalar(s) if s.width == 4 && s.kind == ScalarKind::Uint => {
            Some((0, i128::from(u32::MAX)))
        }
        _ => None,
    }
}

fn extract_loop_bound(
    module: &Module,
    func: &Function,
    cond: Handle<Expression>,
) -> Option<(Handle<LocalVariable>, BinaryOperator, i128)> {
    let Expression::Binary { op, left, right } = func.expressions[cond] else {
        return None;
    };
    if let (Some(var), Some(val)) = (
        extract_loaded_local(func, left),
        eval_const_int(module, func, right),
    ) {
        return Some((var, op, val));
    }
    if let (Some(val), Some(var)) = (
        eval_const_int(module, func, left),
        extract_loaded_local(func, right),
    ) {
        let flipped = match op {
            BinaryOperator::Less => BinaryOperator::Greater,
            BinaryOperator::LessEqual => BinaryOperator::GreaterEqual,
            BinaryOperator::Greater => BinaryOperator::Less,
            BinaryOperator::GreaterEqual => BinaryOperator::LessEqual,
            _ => return None,
        };
        return Some((var, flipped, val));
    }
    None
}

fn extract_loaded_local(
    func: &Function,
    expr: Handle<Expression>,
) -> Option<Handle<LocalVariable>> {
    match func.expressions[expr] {
        Expression::Load { pointer } => match func.expressions[pointer] {
            Expression::LocalVariable(lv) => Some(lv),
            _ => None,
        },
        _ => None,
    }
}

fn extract_loop_step(
    module: &Module,
    func: &Function,
    continuing: &Block,
    counter_var: Handle<LocalVariable>,
) -> Option<i128> {
    let mut delta: Option<i128> = None;
    for stmt in continuing.iter() {
        match stmt {
            Statement::Emit(_) => {}
            Statement::Store { pointer, value } => {
                if delta.is_some() {
                    return None;
                }
                let Expression::LocalVariable(lv) = func.expressions[*pointer] else {
                    return None;
                };
                if lv != counter_var {
                    return None;
                }
                let Expression::Binary { op, left, right } = func.expressions[*value] else {
                    return None;
                };
                let step = if extract_loaded_local(func, left) == Some(counter_var) {
                    eval_const_int(module, func, right)?
                } else if op == BinaryOperator::Add
                    && extract_loaded_local(func, right) == Some(counter_var)
                {
                    eval_const_int(module, func, left)?
                } else {
                    return None;
                };
                delta = match op {
                    BinaryOperator::Add => Some(step),
                    BinaryOperator::Subtract => Some(step.checked_neg()?),
                    _ => return None,
                };
            }
            _ => return None,
        }
    }
    delta.filter(|&d| d != 0)
}

fn compute_trip_count_no_wrap(
    start: i128,
    op: BinaryOperator,
    bound: i128,
    delta: i128,
    min_val: i128,
    max_val: i128,
) -> Option<i128> {
    let trip = match op {
        BinaryOperator::Less if delta > 0 => {
            if start >= bound {
                0
            } else {
                let span = bound.checked_sub(start)?;
                span.checked_add(delta - 1)? / delta
            }
        }
        BinaryOperator::LessEqual if delta > 0 => {
            if start > bound {
                0
            } else {
                let span = bound.checked_sub(start)?.checked_add(1)?;
                span.checked_add(delta - 1)? / delta
            }
        }
        BinaryOperator::Greater if delta < 0 => {
            let step = delta.checked_neg()?;
            if start <= bound {
                0
            } else {
                let span = start.checked_sub(bound)?;
                span.checked_add(step - 1)? / step
            }
        }
        BinaryOperator::GreaterEqual if delta < 0 => {
            let step = delta.checked_neg()?;
            if start < bound {
                0
            } else {
                let span = start.checked_sub(bound)?.checked_add(1)?;
                span.checked_add(step - 1)? / step
            }
        }
        _ => return None,
    };

    if trip > 0 {
        let last_iter = start.checked_add(delta.checked_mul(trip - 1)?)?;
        let post_step = start.checked_add(delta.checked_mul(trip)?)?;
        if last_iter < min_val || last_iter > max_val || post_step < min_val || post_step > max_val
        {
            return None;
        }
    }

    Some(trip)
}

fn counter_mutated_in_slice(
    stmts: &[Statement],
    func: &Function,
    counter: Handle<LocalVariable>,
) -> bool {
    for stmt in stmts {
        match stmt {
            Statement::Store { pointer, .. } => {
                if store_may_mutate_counter(func, *pointer, counter) {
                    return true;
                }
            }
            Statement::Call { arguments, .. }
                if arguments
                    .iter()
                    .any(|&arg| expr_roots_at_local_var(func, arg, 0)) =>
            {
                return true;
            }
            Statement::Block(b) => {
                if counter_mutated_in_slice(&b[..], func, counter) {
                    return true;
                }
            }
            Statement::If { accept, reject, .. } => {
                if counter_mutated_in_slice(&accept[..], func, counter)
                    || counter_mutated_in_slice(&reject[..], func, counter)
                {
                    return true;
                }
            }
            Statement::Switch { cases, .. } => {
                if cases
                    .iter()
                    .any(|c| counter_mutated_in_slice(&c.body[..], func, counter))
                {
                    return true;
                }
            }
            Statement::Loop {
                body, continuing, ..
            } if counter_mutated_in_slice(&body[..], func, counter)
                || counter_mutated_in_slice(&continuing[..], func, counter) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

pub(crate) fn eval_const_int(
    module: &Module,
    func: &Function,
    expr: Handle<Expression>,
) -> Option<i128> {
    eval_const_int_in_arena(module, &func.expressions, expr, 0)
}

fn eval_const_int_in_arena(
    module: &Module,
    arena: &naga::Arena<Expression>,
    expr: Handle<Expression>,
    depth: u8,
) -> Option<i128> {
    if depth > 16 {
        return None;
    }
    match arena[expr] {
        Expression::Literal(Literal::I32(v)) => Some(i128::from(v)),
        Expression::Literal(Literal::U32(v)) => Some(i128::from(v)),
        Expression::Literal(Literal::I64(v)) => Some(i128::from(v)),
        Expression::Literal(Literal::U64(v)) => Some(i128::from(v)),
        Expression::Literal(Literal::AbstractInt(v)) => Some(i128::from(v)),
        Expression::Constant(c) => {
            let init = module.constants[c].init;
            eval_const_int_in_arena(module, &module.global_expressions, init, depth + 1)
        }
        Expression::Unary {
            op: UnaryOperator::Negate,
            expr: inner,
        } => eval_const_int_in_arena(module, arena, inner, depth + 1)?.checked_neg(),
        _ => None,
    }
}
