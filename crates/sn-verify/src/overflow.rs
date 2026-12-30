//! `--strict-no-trap`: a function with an `ensures` claim must not overflow.
//!
//! In the default mode a trap on some inputs does not block `proved`: an input
//! that traps never returns. This pass runs after the lanes and fails closed. A site is proved
//! by the compiler's range prover (`FnIr::proven_arith`) or by the intervals of
//! the verifier, which also see plain `requires` clauses. Each callee must be
//! proved too, and each call must meet its plain `requires` clauses.

use crate::FnVerifyReport;
use crate::analyzer;
use crate::types::{ObligationKind, ObligationReport, ObligationStatus, VerifyVerdict};
use srx_sn::ir::{ContractKind, FnIr, ModuleIr, SpanKey, span_key};
use std::collections::{BTreeMap, BTreeSet};

type Gap = (SpanKey, String);

/// Adds an `Overflow` obligation to each claim whose overflow freedom is not
/// proved. `reports` follows the order of `module.functions`.
pub(crate) fn require_no_overflow(module: &ModuleIr, reports: &mut [FnVerifyReport]) {
    let claims = |f: &FnIr| {
        f.attrs.is_no_trap || f.contracts.iter().any(|c| c.kind == ContractKind::Ensures)
    };
    if !module.functions.iter().any(claims) {
        return;
    }
    let local = local_gaps(module);
    let tainted = tainted_fns(module, &local);
    for ((func, mut gaps), report) in module.functions.iter().zip(local).zip(reports) {
        if !claims(func) {
            continue;
        }
        let callees: BTreeSet<&String> = func.body_callees.iter().collect();
        gaps.extend(
            callees
                .into_iter()
                .filter(|name| tainted.contains(name.as_str()))
                .map(|name| {
                    (
                        span_key(func.span),
                        format!("integer overflow is not proved absent in callee '{name}'"),
                    )
                }),
        );
        if gaps.is_empty() {
            continue;
        }
        report.unknown += gaps.len();
        if report.verdict == VerifyVerdict::Proved {
            report.verdict = VerifyVerdict::Unknown;
        }
        report
            .obligations
            .extend(
                gaps.into_iter()
                    .map(|((line, col, ..), detail)| ObligationReport {
                        kind: ObligationKind::Overflow,
                        line,
                        col,
                        status: ObligationStatus::Unknown,
                        detail,
                    }),
            );
    }
}

/// For each function, the sites and the calls in its own body that can end in an
/// overflow trap.
fn local_gaps(module: &ModuleIr) -> Vec<Vec<Gap>> {
    let summaries = analyzer::build_module_summaries(module);
    module
        .functions
        .iter()
        .map(|func| {
            let walk = analyzer::walk_overflow(module, func, &summaries);
            let sites = func
                .arith_sites
                .keys()
                .filter(|site| !func.proven_arith.contains(site) && !walk.proved.contains(site))
                .map(|site| (*site, "integer overflow is not proved absent".to_owned()));
            let calls = walk.unmet_calls.iter().map(|(site, callee)| {
                (
                    *site,
                    format!("the 'requires' clause of '{callee}' is not proved"),
                )
            });
            sites.chain(calls).collect()
        })
        .collect()
}

/// The functions that have a gap or reach one through calls. A worklist over the
/// reversed call graph, so a long chain needs no deep stack.
fn tainted_fns<'a>(module: &'a ModuleIr, local: &[Vec<Gap>]) -> BTreeSet<&'a str> {
    let mut callers: BTreeMap<&str, Vec<&'a str>> = BTreeMap::new();
    for func in &module.functions {
        for callee in &func.body_callees {
            callers.entry(callee).or_default().push(&func.name);
        }
    }
    let mut tainted: BTreeSet<&'a str> = module
        .functions
        .iter()
        .zip(local)
        .filter(|(_, gaps)| !gaps.is_empty())
        .map(|(f, _)| f.name.as_str())
        .collect();
    let mut work: Vec<&str> = tainted.iter().copied().collect();
    while let Some(name) = work.pop() {
        for &caller in callers.get(name).into_iter().flatten() {
            if tainted.insert(caller) {
                work.push(caller);
            }
        }
    }
    tainted
}

#[cfg(test)]
mod tests {
    use super::tainted_fns;

    /// Taint passes up a call chain that is too long for recursion.
    #[test]
    fn taint_reaches_the_root_of_a_long_call_chain() -> Result<(), String> {
        let mut module =
            srx_sn::check_source("chain.sn", "pub fn g(x: U8) -> U8 ! {} {\n    x\n}\n")
                .map_err(|d| format!("{d:?}"))?;
        let template = module.functions.pop().ok_or("missing function")?;
        let len = 100_000;
        module.functions = (0..len)
            .map(|i| {
                let mut f = template.clone();
                f.name = format!("g{i}");
                f.body_callees = if i == 0 {
                    Vec::new()
                } else {
                    vec![format!("g{}", i - 1)]
                };
                f
            })
            .collect();
        let mut local = vec![Vec::new(); len];
        assert!(tainted_fns(&module, &local).is_empty());
        local[0].push(((1, 1, 1, 0, 0), "gap".to_owned()));
        assert_eq!(tainted_fns(&module, &local).len(), len);
        Ok(())
    }
}
