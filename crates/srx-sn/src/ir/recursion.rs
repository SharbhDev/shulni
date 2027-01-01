//! Call-graph stack closure and recursion detection for static SRAM budgets (`G5`, `SN-P07`).
//!
//! The pass builds the direct call graph of one checked module from `FnIr::body_callees`.
//! It finds strongly connected components (SCCs) with an iterative Tarjan walk, so deep
//! call chains cannot overflow the host stack. It then computes the worst-case stack depth
//! as the largest sum of frames along one call path of the SCC condensation.
//!
//! A recursive SCC (two or more members, or one member that calls itself) has no static
//! bound. The pass reports it in `recursive_sccs` and sets `stack_bounded = false`. In that
//! case `max_stack_path_bytes` is a lower bound that counts each SCC member one time.
//!
//! Callees that are not module functions (for example `extern fn` leaves) add no frame.

use super::ModuleIr;
use std::collections::BTreeMap;

/// Per-call overhead in bytes: the `LR` push plus `AAPCS` 8-byte stack alignment on
/// ARMv8-M (`thumbv8m.main`). The pass adds it to each function frame on a call path.
pub const CALL_OVERHEAD_BYTES: usize = 8;

/// One call-graph node: function name, frame bytes, and direct callee names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallNode {
    pub name: String,
    pub frame_bytes: usize,
    pub callees: Vec<String>,
}

/// Worst-case stack closure over the call graph of one module or corpus.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StackClosure {
    /// Largest sum of `frame_bytes + CALL_OVERHEAD_BYTES` along one call path.
    pub max_stack_path_bytes: usize,
    /// Function names on the worst-case path, from root to leaf.
    pub max_stack_path: Vec<String>,
    /// Sorted members of each recursive SCC, sorted by first member.
    pub recursive_sccs: Vec<Vec<String>>,
    /// `true` when no recursive SCC exists, so `max_stack_path_bytes` is exact.
    pub stack_bounded: bool,
}

/// Builds call nodes from the functions of a checked module.
pub fn call_nodes(module: &ModuleIr) -> Vec<CallNode> {
    module
        .functions
        .iter()
        .map(|f| CallNode {
            name: f.name.clone(),
            frame_bytes: f.frame_layout.frame_bytes,
            callees: f.body_callees.clone(),
        })
        .collect()
}

/// Computes the stack closure of a checked module.
pub fn analyze_module(module: &ModuleIr) -> StackClosure {
    analyze(&call_nodes(module))
}

/// Returns the SCCs of the call graph in reverse topological order (callees first).
fn tarjan_sccs(adj: &[Vec<usize>]) -> Vec<Vec<usize>> {
    const UNSEEN: usize = usize::MAX;
    let n = adj.len();
    let mut index = vec![UNSEEN; n];
    let mut low = vec![0usize; n];
    let mut on_stack = vec![false; n];
    let mut stack: Vec<usize> = Vec::new();
    let mut sccs: Vec<Vec<usize>> = Vec::new();
    let mut next_index = 0usize;
    for root in 0..n {
        if index[root] != UNSEEN {
            continue;
        }
        let mut work: Vec<(usize, usize)> = vec![(root, 0)];
        index[root] = next_index;
        low[root] = next_index;
        next_index += 1;
        stack.push(root);
        on_stack[root] = true;
        while let Some(&(v, edge)) = work.last() {
            if let Some(&w) = adj[v].get(edge) {
                if let Some(top) = work.last_mut() {
                    top.1 += 1;
                }
                if index[w] == UNSEEN {
                    index[w] = next_index;
                    low[w] = next_index;
                    next_index += 1;
                    stack.push(w);
                    on_stack[w] = true;
                    work.push((w, 0));
                } else if on_stack[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            work.pop();
            if let Some(&(parent, _)) = work.last() {
                low[parent] = low[parent].min(low[v]);
            }
            if low[v] == index[v] {
                let mut scc = Vec::new();
                while let Some(w) = stack.pop() {
                    on_stack[w] = false;
                    scc.push(w);
                    if w == v {
                        break;
                    }
                }
                sccs.push(scc);
            }
        }
    }
    sccs
}

/// Computes the worst-case stack closure and recursive SCCs of a call graph.
pub fn analyze(nodes: &[CallNode]) -> StackClosure {
    let mut by_name: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, node) in nodes.iter().enumerate() {
        by_name.entry(node.name.as_str()).or_insert(i);
    }
    let adj: Vec<Vec<usize>> = nodes
        .iter()
        .map(|node| {
            let mut out: Vec<usize> = node
                .callees
                .iter()
                .filter_map(|c| by_name.get(c.as_str()).copied())
                .collect();
            out.sort_unstable();
            out.dedup();
            out
        })
        .collect();

    let sccs = tarjan_sccs(&adj);
    let mut scc_of = vec![0usize; nodes.len()];
    for (sid, scc) in sccs.iter().enumerate() {
        for &v in scc {
            scc_of[v] = sid;
        }
    }

    let mut recursive_sccs: Vec<Vec<String>> = Vec::new();
    // Tarjan emits callee SCCs before caller SCCs, so one forward pass is a valid DP order.
    let mut cost = vec![0usize; sccs.len()];
    let mut next: Vec<Option<usize>> = vec![None; sccs.len()];
    let mut entry: Vec<usize> = vec![0; sccs.len()];
    for (sid, scc) in sccs.iter().enumerate() {
        let recursive = scc.len() > 1 || scc.iter().any(|&v| adj[v].contains(&v));
        if recursive {
            let mut names: Vec<String> = scc.iter().map(|&v| nodes[v].name.clone()).collect();
            names.sort();
            recursive_sccs.push(names);
        }
        let own: usize = scc.iter().fold(0usize, |acc, &v| {
            acc.saturating_add(nodes[v].frame_bytes.saturating_add(CALL_OVERHEAD_BYTES))
        });
        let mut best: Option<usize> = None;
        for &v in scc {
            for &w in &adj[v] {
                let ws = scc_of[w];
                if ws == sid {
                    continue;
                }
                if best.is_none_or(|b| cost[ws] > cost[b] || (cost[ws] == cost[b] && ws < b)) {
                    best = Some(ws);
                }
            }
        }
        cost[sid] = own.saturating_add(best.map_or(0, |b| cost[b]));
        next[sid] = best;
        entry[sid] = scc
            .iter()
            .copied()
            .min_by(|&a, &b| nodes[a].name.cmp(&nodes[b].name))
            .unwrap_or(0);
    }
    recursive_sccs.sort();

    let root = (0..sccs.len()).max_by(|&a, &b| {
        cost[a]
            .cmp(&cost[b])
            .then_with(|| nodes[entry[b]].name.cmp(&nodes[entry[a]].name))
    });
    let mut max_stack_path = Vec::new();
    let mut cursor = root;
    while let Some(sid) = cursor {
        let mut members: Vec<&str> = sccs[sid].iter().map(|&v| nodes[v].name.as_str()).collect();
        members.sort_unstable();
        max_stack_path.extend(members.into_iter().map(str::to_owned));
        cursor = next[sid];
    }

    StackClosure {
        max_stack_path_bytes: root.map_or(0, |r| cost[r]),
        max_stack_path,
        stack_bounded: recursive_sccs.is_empty(),
        recursive_sccs,
    }
}

/// Builds the `MCU_REC` message with an ASD-STE100 repair hint for one recursive SCC.
pub(super) fn mcu_recursion_message(scc: &[String]) -> String {
    format!(
        "Recursion is forbidden on RP2350 McuRp2350 profile in SCC: {} (G5). The static stack budget has no bound for a recursive call. Hint: replace the recursive call with a bounded 'for' or 'while' loop.",
        scc.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::{CALL_OVERHEAD_BYTES, CallNode, analyze, mcu_recursion_message};

    fn node(name: &str, frame: usize, callees: &[&str]) -> CallNode {
        CallNode {
            name: name.to_owned(),
            frame_bytes: frame,
            callees: callees.iter().map(|c| (*c).to_owned()).collect(),
        }
    }

    #[test]
    fn acyclic_graph_sums_frames_along_deepest_path() {
        let nodes = vec![
            node("main", 32, &["a", "b"]),
            node("a", 16, &["leaf"]),
            node("b", 64, &[]),
            node("leaf", 8, &["ext_io"]),
        ];
        let c = analyze(&nodes);
        assert!(c.stack_bounded);
        assert!(c.recursive_sccs.is_empty());
        // main(32) + b(64) beats main(32) + a(16) + leaf(8).
        assert_eq!(c.max_stack_path_bytes, 32 + 64 + 2 * CALL_OVERHEAD_BYTES);
        assert_eq!(c.max_stack_path, vec!["main".to_owned(), "b".to_owned()]);
    }

    #[test]
    fn self_recursion_is_reported_as_unbounded() {
        let c = analyze(&[node("r", 0, &["r"])]);
        assert!(!c.stack_bounded);
        assert_eq!(c.recursive_sccs, vec![vec!["r".to_owned()]]);
        assert_eq!(c.max_stack_path_bytes, CALL_OVERHEAD_BYTES);
    }

    #[test]
    fn mutual_recursion_forms_one_scc() {
        let nodes = vec![
            node("top", 4, &["even"]),
            node("even", 8, &["odd"]),
            node("odd", 8, &["even"]),
        ];
        let c = analyze(&nodes);
        assert!(!c.stack_bounded);
        assert_eq!(
            c.recursive_sccs,
            vec![vec!["even".to_owned(), "odd".to_owned()]]
        );
        assert_eq!(c.max_stack_path, vec!["top", "even", "odd"]);
    }

    #[test]
    fn empty_graph_is_bounded_with_zero_depth() {
        let c = analyze(&[]);
        assert!(c.stack_bounded);
        assert_eq!(c.max_stack_path_bytes, 0);
        assert!(c.max_stack_path.is_empty());
    }

    #[test]
    fn long_chain_does_not_overflow_host_stack() {
        #[cfg(miri)]
        let n = 500usize;
        #[cfg(not(miri))]
        let n = 50_000usize;
        let nodes: Vec<CallNode> = (0..n)
            .map(|i| {
                let callee = format!("f{}", i + 1);
                CallNode {
                    name: format!("f{i}"),
                    frame_bytes: 1,
                    callees: if i + 1 < n { vec![callee] } else { Vec::new() },
                }
            })
            .collect();
        let c = analyze(&nodes);
        assert!(c.stack_bounded);
        assert_eq!(c.max_stack_path_bytes, n * (1 + CALL_OVERHEAD_BYTES));
        assert_eq!(c.max_stack_path.len(), n);
    }

    #[test]
    fn mcu_message_names_scc_and_gives_loop_hint() {
        let msg = mcu_recursion_message(&["r".to_owned()]);
        assert!(msg.contains("SCC: r (G5)"));
        assert!(msg.contains("Hint: replace the recursive call with a bounded"));
    }
}
