//! Iterative Tarjan SCC recursion ban and bottom-up saturating cost analysis.

use std::collections::HashMap;

use naga::{Block, Expression, Function, Handle, LocalVariable, MathFunction, Module, Statement};

use crate::types::{
    CostReceipt, DiagnosticCode, MAX_BUILTIN_TEXTURE_SAMPLES, MAX_LOOP_NESTING, MAX_STATIC_OPS,
    MAX_WEIGHTED_OPS, ProfileTier, ShaderDiagnostic, ShaderError,
};
use crate::verify::{Deadline, loops};

const WEIGHT_ALU: u32 = 1;
const WEIGHT_CALL: u32 = 1;
const WEIGHT_TRANSCENDENTAL: u32 = 4;
const WEIGHT_TEXTURE_SAMPLE: u32 = 16;

#[derive(Clone, Copy, Default)]
struct FnCost {
    ops: u32,
    static_ops: u32,
    taps: u32,
    static_taps: u32,
    max_loop_trip: u32,
    max_loop_depth: u32,
}

#[derive(Clone, Copy, Default)]
struct BlockCost {
    ops: u32,
    static_ops: u32,
    taps: u32,
    static_taps: u32,
}

impl BlockCost {
    fn add_seq(
        &mut self,
        file: &str,
        other: Self,
        profile: ProfileTier,
    ) -> Result<(), ShaderError> {
        self.ops = add_ops_checked(
            file,
            self.ops,
            other.ops,
            MAX_WEIGHTED_OPS,
            "weighted IR operation budget exceeded",
        )?;
        self.static_ops = add_ops_checked(
            file,
            self.static_ops,
            other.static_ops,
            MAX_STATIC_OPS,
            "static emitted operation budget exceeded",
        )?;
        self.taps = self.taps.saturating_add(other.taps);
        self.static_taps = self.static_taps.saturating_add(other.static_taps);
        check_tap_limit(file, profile, self.taps)?;
        check_tap_limit(file, profile, self.static_taps)?;
        Ok(())
    }
}

struct Frame {
    node: usize,
    next_edge: usize,
}

pub(crate) fn tarjan_scc_order(
    file: &str,
    module: &Module,
    deadline: &Deadline<'_>,
) -> Result<Vec<Handle<Function>>, ShaderError> {
    let handles: Vec<Handle<Function>> = module.functions.iter().map(|(h, _)| h).collect();
    let idx_map: HashMap<Handle<Function>, usize> =
        handles.iter().enumerate().map(|(i, h)| (*h, i)).collect();

    let mut adj: Vec<Vec<usize>> = Vec::with_capacity(handles.len());
    for &h in &handles {
        deadline.check()?;
        let mut callees = Vec::new();
        collect_callees(&module.functions[h].body, &idx_map, &mut callees, deadline)?;
        callees.sort_unstable();
        callees.dedup();
        adj.push(callees);
    }

    let n = handles.len();
    let mut index_counter: usize = 0;
    let mut indices: Vec<Option<usize>> = vec![None; n];
    let mut lowlink = vec![0usize; n];
    let mut on_stack = vec![false; n];
    let mut tarjan_stack = Vec::new();
    let mut dfs_stack: Vec<Frame> = Vec::new();
    let mut topo_order = Vec::with_capacity(n);

    for start in 0..n {
        if indices[start].is_some() {
            continue;
        }
        indices[start] = Some(index_counter);
        lowlink[start] = index_counter;
        index_counter = index_counter.saturating_add(1);
        tarjan_stack.push(start);
        on_stack[start] = true;
        dfs_stack.push(Frame {
            node: start,
            next_edge: 0,
        });

        while let Some(frame) = dfs_stack.last_mut() {
            deadline.check()?;
            let v = frame.node;
            if frame.next_edge < adj[v].len() {
                let w = adj[v][frame.next_edge];
                frame.next_edge += 1;
                if w == v {
                    return Err(ShaderError::verify(ShaderDiagnostic::simple(
                        file,
                        1,
                        1,
                        DiagnosticCode::Recursion,
                        "direct recursion detected by Tarjan SCC",
                    )));
                }
                match indices[w] {
                    None => {
                        indices[w] = Some(index_counter);
                        lowlink[w] = index_counter;
                        index_counter = index_counter.saturating_add(1);
                        tarjan_stack.push(w);
                        on_stack[w] = true;
                        dfs_stack.push(Frame {
                            node: w,
                            next_edge: 0,
                        });
                    }
                    Some(w_idx) if on_stack[w] => {
                        lowlink[v] = lowlink[v].min(w_idx);
                    }
                    Some(_) => {}
                }
            } else {
                dfs_stack.pop();
                if let Some(parent) = dfs_stack.last() {
                    lowlink[parent.node] = lowlink[parent.node].min(lowlink[v]);
                }
                if Some(lowlink[v]) == indices[v] {
                    let mut scc_size = 0usize;
                    while let Some(w) = tarjan_stack.pop() {
                        on_stack[w] = false;
                        scc_size += 1;
                        topo_order.push(handles[w]);
                        if w == v {
                            break;
                        }
                    }
                    if scc_size > 1 {
                        return Err(ShaderError::verify(ShaderDiagnostic::simple(
                            file,
                            1,
                            1,
                            DiagnosticCode::Recursion,
                            "mutual recursion detected by Tarjan SCC",
                        )));
                    }
                }
            }
        }
    }

    Ok(topo_order)
}

fn collect_callees(
    block: &Block,
    idx_map: &HashMap<Handle<Function>, usize>,
    out: &mut Vec<usize>,
    deadline: &Deadline<'_>,
) -> Result<(), ShaderError> {
    let mut stack = vec![block];
    while let Some(cur) = stack.pop() {
        deadline.check()?;
        for stmt in cur.iter() {
            match stmt {
                Statement::Call { function, .. } => {
                    if let Some(&idx) = idx_map.get(function) {
                        out.push(idx);
                    }
                }
                Statement::Block(b) => stack.push(b),
                Statement::If { accept, reject, .. } => {
                    stack.push(accept);
                    stack.push(reject);
                }
                Statement::Switch { cases, .. } => {
                    for case in cases {
                        stack.push(&case.body);
                    }
                }
                Statement::Loop {
                    body, continuing, ..
                } => {
                    stack.push(body);
                    stack.push(continuing);
                }
                _ => {}
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn verify_costs(
    file: &str,
    module: &Module,
    profile: ProfileTier,
    topo_order: &[Handle<Function>],
    source_bytes: usize,
    uniform_bytes: u32,
    local_bytes: u32,
    deadline: &Deadline<'_>,
) -> Result<CostReceipt, ShaderError> {
    let mut fn_costs: HashMap<Handle<Function>, FnCost> = HashMap::new();
    for &fh in topo_order {
        deadline.check()?;
        let cost = cost_function(
            file,
            module,
            &module.functions[fh],
            profile,
            &fn_costs,
            deadline,
        )?;
        fn_costs.insert(fh, cost);
    }

    let mut total = BlockCost::default();
    let mut max_loop_trip: u32 = 0;

    for ep in &module.entry_points {
        deadline.check()?;
        let ep_cost = cost_function(file, module, &ep.function, profile, &fn_costs, deadline)?;
        total.add_seq(
            file,
            BlockCost {
                ops: ep_cost.ops,
                static_ops: ep_cost.static_ops,
                taps: ep_cost.taps,
                static_taps: ep_cost.static_taps,
            },
            profile,
        )?;
        max_loop_trip = max_loop_trip.max(ep_cost.max_loop_trip);
    }

    Ok(CostReceipt {
        source_bytes,
        weighted_ir_ops: total.ops,
        texture_samples: total.taps,
        uniform_bytes,
        local_bytes,
        max_loop_trip,
    })
}

fn check_tap_limit(file: &str, profile: ProfileTier, taps: u32) -> Result<(), ShaderError> {
    match profile {
        ProfileTier::Layer0BgV1 if taps > 0 => Err(ShaderError::verify(ShaderDiagnostic::bounded(
            file,
            1,
            1,
            DiagnosticCode::Resource,
            0,
            u64::from(taps),
            "texture sample forbidden in layer0_bg_v1",
        ))),
        ProfileTier::BuiltinPostFxV1 if taps > MAX_BUILTIN_TEXTURE_SAMPLES => {
            Err(ShaderError::verify(ShaderDiagnostic::bounded(
                file,
                1,
                1,
                DiagnosticCode::Resource,
                u64::from(MAX_BUILTIN_TEXTURE_SAMPLES),
                u64::from(taps),
                "texture sample limit exceeded in builtin_post_fx_v1",
            )))
        }
        _ => Ok(()),
    }
}

fn cost_function(
    file: &str,
    module: &Module,
    func: &Function,
    profile: ProfileTier,
    fn_costs: &HashMap<Handle<Function>, FnCost>,
    deadline: &Deadline<'_>,
) -> Result<FnCost, ShaderError> {
    let mut const_locals: HashMap<Handle<LocalVariable>, i128> = HashMap::new();
    for (lh, lv) in func.local_variables.iter() {
        if let Some(init) = lv.init
            && let Some(v) = loops::eval_const_int(module, func, init)
        {
            const_locals.insert(lh, v);
        }
    }

    let mut ctx = CostCtx {
        file,
        module,
        func,
        profile,
        fn_costs,
        deadline,
        const_locals,
        loop_depth: 0,
        max_loop_trip: 0,
        max_loop_depth: 0,
    };
    let bc = ctx.walk_block(&func.body)?;
    Ok(FnCost {
        ops: bc.ops,
        static_ops: bc.static_ops,
        taps: bc.taps,
        static_taps: bc.static_taps,
        max_loop_trip: ctx.max_loop_trip,
        max_loop_depth: ctx.max_loop_depth,
    })
}

struct CostCtx<'a> {
    file: &'a str,
    module: &'a Module,
    func: &'a Function,
    profile: ProfileTier,
    fn_costs: &'a HashMap<Handle<Function>, FnCost>,
    deadline: &'a Deadline<'a>,
    const_locals: HashMap<Handle<LocalVariable>, i128>,
    loop_depth: u32,
    max_loop_trip: u32,
    max_loop_depth: u32,
}

impl CostCtx<'_> {
    fn walk_block(&mut self, block: &Block) -> Result<BlockCost, ShaderError> {
        self.walk_slice(&block[..])
    }

    fn walk_slice(&mut self, stmts: &[Statement]) -> Result<BlockCost, ShaderError> {
        let mut total = BlockCost::default();

        for stmt in stmts.iter() {
            self.deadline.check()?;
            match stmt {
                Statement::Emit(range) => {
                    for expr_handle in range.clone() {
                        let (e_ops, e_taps) = self.cost_expr(expr_handle)?;
                        total.add_seq(
                            self.file,
                            BlockCost {
                                ops: e_ops,
                                static_ops: e_ops,
                                taps: e_taps,
                                static_taps: e_taps,
                            },
                            self.profile,
                        )?;
                    }
                }
                Statement::Store { pointer, value } => {
                    if let Expression::LocalVariable(lv) = self.func.expressions[*pointer] {
                        if let Some(val) = loops::eval_const_int(self.module, self.func, *value) {
                            self.const_locals.insert(lv, val);
                        } else {
                            self.const_locals.remove(&lv);
                        }
                    } else if let Some(lv) = loops::root_local_var(self.func, *pointer) {
                        self.const_locals.remove(&lv);
                    }
                }
                Statement::Call {
                    function,
                    arguments,
                    ..
                } => {
                    loops::reject_local_pointer_args(self.file, self.func, arguments)?;
                    self.const_locals.clear();
                    let callee = self.fn_costs.get(function).copied().unwrap_or_default();
                    let combined_depth = self.loop_depth.saturating_add(callee.max_loop_depth);
                    if combined_depth > MAX_LOOP_NESTING {
                        return Err(ShaderError::verify(ShaderDiagnostic::bounded(
                            self.file,
                            1,
                            1,
                            DiagnosticCode::Loop,
                            u64::from(MAX_LOOP_NESTING),
                            u64::from(combined_depth),
                            "cross-function loop nesting exceeds limit",
                        )));
                    }
                    self.max_loop_depth = self.max_loop_depth.max(combined_depth);
                    self.max_loop_trip = self.max_loop_trip.max(callee.max_loop_trip);
                    total.add_seq(
                        self.file,
                        BlockCost {
                            ops: WEIGHT_CALL.saturating_add(callee.ops),
                            static_ops: WEIGHT_CALL.saturating_add(callee.static_ops),
                            taps: callee.taps,
                            static_taps: callee.static_taps,
                        },
                        self.profile,
                    )?;
                }
                Statement::Block(b) => {
                    let bc = self.walk_block(b)?;
                    total.add_seq(self.file, bc, self.profile)?;
                }
                Statement::If { accept, reject, .. } => {
                    self.const_locals.clear();
                    let a = self.walk_block(accept)?;
                    self.const_locals.clear();
                    let r = self.walk_block(reject)?;
                    self.const_locals.clear();
                    total.add_seq(
                        self.file,
                        BlockCost {
                            ops: a.ops.max(r.ops),
                            static_ops: a.static_ops.saturating_add(r.static_ops),
                            taps: a.taps.max(r.taps),
                            static_taps: a.static_taps.saturating_add(r.static_taps),
                        },
                        self.profile,
                    )?;
                }
                Statement::Switch { cases, .. } => {
                    self.const_locals.clear();
                    let mut branch = BlockCost::default();
                    for case in cases {
                        self.const_locals.clear();
                        let c = self.walk_block(&case.body)?;
                        branch.ops = branch.ops.max(c.ops);
                        branch.taps = branch.taps.max(c.taps);
                        branch.static_ops = add_ops_checked(
                            self.file,
                            branch.static_ops,
                            c.static_ops,
                            MAX_STATIC_OPS,
                            "static emitted operation budget exceeded across switch",
                        )?;
                        branch.static_taps = branch.static_taps.saturating_add(c.static_taps);
                        check_tap_limit(self.file, self.profile, branch.static_taps)?;
                    }
                    self.const_locals.clear();
                    total.add_seq(self.file, branch, self.profile)?;
                }
                Statement::Loop {
                    body,
                    continuing,
                    break_if,
                } => {
                    let lc = self.walk_loop(body, continuing, *break_if)?;
                    total.add_seq(self.file, lc, self.profile)?;
                }
                Statement::Break
                | Statement::Continue
                | Statement::Return { .. }
                | Statement::Kill => {}
                Statement::Atomic { .. }
                | Statement::ImageAtomic { .. }
                | Statement::ImageStore { .. }
                | Statement::WorkGroupUniformLoad { .. }
                | Statement::ControlBarrier(_)
                | Statement::MemoryBarrier(_)
                | Statement::RayQuery { .. }
                | Statement::RayPipelineFunction(_)
                | Statement::HitObject { .. }
                | Statement::SubgroupBallot { .. }
                | Statement::SubgroupGather { .. }
                | Statement::SubgroupCollectiveOperation { .. }
                | Statement::SubgroupBallotFindBit { .. }
                | Statement::CooperativeStore { .. }
                | Statement::DebugPrintf { .. } => {
                    return Err(ShaderError::verify(ShaderDiagnostic::simple(
                        self.file,
                        1,
                        1,
                        DiagnosticCode::Resource,
                        format!("disallowed statement in shader body: {stmt:?}"),
                    )));
                }
            }
        }

        Ok(total)
    }

    fn walk_loop(
        &mut self,
        body: &Block,
        continuing: &Block,
        break_if: Option<Handle<Expression>>,
    ) -> Result<BlockCost, ShaderError> {
        let next_depth = self.loop_depth.saturating_add(1);
        if next_depth > MAX_LOOP_NESTING {
            return Err(ShaderError::verify(ShaderDiagnostic::bounded(
                self.file,
                1,
                1,
                DiagnosticCode::Loop,
                u64::from(MAX_LOOP_NESTING),
                u64::from(next_depth),
                "loop nesting depth exceeds limit",
            )));
        }
        if break_if.is_some() {
            return Err(ShaderError::verify(ShaderDiagnostic::simple(
                self.file,
                1,
                1,
                DiagnosticCode::Loop,
                "loop with break_if is not allowed; use constant bounded for-loop 0..K",
            )));
        }

        let (trip, guard_idx) = loops::analyze_for_loop(
            self.file,
            self.module,
            self.func,
            &self.const_locals,
            body,
            continuing,
        )?;
        self.max_loop_trip = self.max_loop_trip.max(trip);
        self.max_loop_depth = self.max_loop_depth.max(next_depth);
        self.const_locals.clear();

        self.loop_depth = next_depth;
        let pre = self.walk_slice(&body[..guard_idx])?;
        let post = self.walk_slice(&body[guard_idx..])?;
        let c = self.walk_block(continuing)?;
        self.loop_depth -= 1;
        self.const_locals.clear();

        let pre_iters = trip.saturating_add(1);
        let pre_ops = pre_iters.saturating_mul(pre.ops);
        let iter_ops = post.ops.saturating_add(c.ops);
        let total_ops = add_ops_checked(
            self.file,
            pre_ops,
            trip.saturating_mul(iter_ops),
            MAX_WEIGHTED_OPS,
            "loop-multiplied operation cost exceeds budget",
        )?;
        let static_ops = add_ops_checked(
            self.file,
            pre.static_ops.saturating_add(post.static_ops),
            c.static_ops,
            MAX_STATIC_OPS,
            "static emitted operation budget exceeded in loop",
        )?;
        let pre_taps = pre_iters.saturating_mul(pre.taps);
        let iter_taps = post.taps.saturating_add(c.taps);
        let total_taps = pre_taps.saturating_add(trip.saturating_mul(iter_taps));
        let static_taps = pre
            .static_taps
            .saturating_add(post.static_taps)
            .saturating_add(c.static_taps);
        check_tap_limit(self.file, self.profile, total_taps)?;
        check_tap_limit(self.file, self.profile, static_taps)?;
        Ok(BlockCost {
            ops: total_ops,
            static_ops,
            taps: total_taps,
            static_taps,
        })
    }

    fn cost_expr(&self, expr_handle: Handle<Expression>) -> Result<(u32, u32), ShaderError> {
        let expr = &self.func.expressions[expr_handle];
        match expr {
            Expression::Literal(_)
            | Expression::Constant(_)
            | Expression::ZeroValue(_)
            | Expression::FunctionArgument(_)
            | Expression::GlobalVariable(_)
            | Expression::LocalVariable(_)
            | Expression::Load { .. }
            | Expression::CallResult(_) => Ok((0, 0)),

            Expression::Compose { .. }
            | Expression::Access { .. }
            | Expression::AccessIndex { .. }
            | Expression::Splat { .. }
            | Expression::Swizzle { .. }
            | Expression::Unary { .. }
            | Expression::Binary { .. }
            | Expression::Select { .. }
            | Expression::Derivative { .. }
            | Expression::Relational { .. }
            | Expression::As { .. }
            | Expression::Bitcast { .. } => Ok((WEIGHT_ALU, 0)),

            Expression::Math { fun, .. } => {
                let weight = if is_transcendental(*fun) {
                    WEIGHT_TRANSCENDENTAL
                } else {
                    WEIGHT_ALU
                };
                Ok((weight, 0))
            }

            Expression::ImageSample { .. } | Expression::ImageLoad { .. } => {
                if self.profile == ProfileTier::Layer0BgV1 {
                    return Err(ShaderError::verify(ShaderDiagnostic::simple(
                        self.file,
                        1,
                        1,
                        DiagnosticCode::Resource,
                        "texture sample/load forbidden in layer0_bg_v1",
                    )));
                }
                Ok((WEIGHT_TEXTURE_SAMPLE, 1))
            }

            Expression::ImageQuery { .. } => {
                if self.profile == ProfileTier::Layer0BgV1 {
                    return Err(ShaderError::verify(ShaderDiagnostic::simple(
                        self.file,
                        1,
                        1,
                        DiagnosticCode::Resource,
                        "texture query forbidden in layer0_bg_v1",
                    )));
                }
                Ok((WEIGHT_ALU, 0))
            }

            Expression::Override(_)
            | Expression::AtomicResult { .. }
            | Expression::WorkGroupUniformLoadResult { .. }
            | Expression::ArrayLength(_)
            | Expression::RayQueryVertexPositions { .. }
            | Expression::RayQueryProceedResult
            | Expression::RayQueryGetIntersection { .. }
            | Expression::HitObjectQuery { .. }
            | Expression::SubgroupBallotResult
            | Expression::SubgroupOperationResult { .. }
            | Expression::CooperativeLoad { .. }
            | Expression::CooperativeMultiplyAdd { .. } => {
                Err(ShaderError::verify(ShaderDiagnostic::simple(
                    self.file,
                    1,
                    1,
                    DiagnosticCode::Resource,
                    format!("disallowed expression in shader: {expr:?}"),
                )))
            }
        }
    }
}

const fn is_transcendental(fun: MathFunction) -> bool {
    matches!(
        fun,
        MathFunction::Sin
            | MathFunction::Cos
            | MathFunction::Tan
            | MathFunction::Sinh
            | MathFunction::Cosh
            | MathFunction::Tanh
            | MathFunction::Asin
            | MathFunction::Acos
            | MathFunction::Atan
            | MathFunction::Atan2
            | MathFunction::Asinh
            | MathFunction::Acosh
            | MathFunction::Atanh
            | MathFunction::Exp
            | MathFunction::Exp2
            | MathFunction::Log
            | MathFunction::Log2
            | MathFunction::Pow
            | MathFunction::Sqrt
            | MathFunction::InverseSqrt
    )
}

fn add_ops_checked(
    file: &str,
    current: u32,
    add: u32,
    limit: u32,
    message: &str,
) -> Result<u32, ShaderError> {
    let next = current.saturating_add(add);
    if next > limit {
        return Err(ShaderError::verify(ShaderDiagnostic::bounded(
            file,
            1,
            1,
            DiagnosticCode::Cost,
            u64::from(limit),
            u64::from(next),
            message,
        )));
    }
    Ok(next)
}
