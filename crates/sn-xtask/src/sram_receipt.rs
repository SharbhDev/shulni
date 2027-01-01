//! `G5` post-link static stack closure receipt for `RP2350` (`cargo xtask bench sram --receipt`).
//!
//! Pipeline: `srx-sn emit-c11 --profile rp2350` on the probe, `arm-none-eabi-gcc` with
//! `-fstack-usage -fcallgraph-info=su` per translation unit, a freestanding link with
//! `--no-undefined` and a link map, then `arm-none-eabi-size` and `arm-none-eabi-nm` on the ELF.
//! The pass merges the per-unit `.ci` call graphs, rejects cycles, dynamic frames, and indirect
//! calls, and computes the worst-case stack along the call graph from each core entry.
//! Pure `std`, zero dependencies.

use crate::bench::{
    CRYPTO_ARENA_BYTES, DUAL_ISR_BYTES, RP2350_LIMIT_BYTES, TempDirGuard, check_forbidden_symbols,
    ensure_real_parent_dir, write_atomic_nofollow,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Core entry functions emitted from `probes/rp2350/main.sn`.
pub const CORE0_ENTRY: &str = "sn_core0_step";
/// Core 1 entry function emitted from `probes/rp2350/main.sn`.
pub const CORE1_ENTRY: &str = "sn_core1_drain";
/// Reset entry in `bench/rp2350/glue.c`.
pub const RESET_ENTRY: &str = "sn_rp2350_reset";
/// GCC node title for a call through a function pointer.
const INDIRECT_CALL: &str = "__indirect_call";
const MAX_CI_BYTES: u64 = 8 * 1024 * 1024;
const GCC_FLAGS: [&str; 13] = [
    "-mcpu=cortex-m33",
    "-mthumb",
    "-std=c11",
    "-pedantic-errors",
    "-Werror",
    "-ffreestanding",
    "-O2",
    "-fstack-usage",
    "-fcallgraph-info=su",
    "-ffunction-sections",
    "-fdata-sections",
    "-I.",
    "-c",
];

/// Merged post-link call graph with per-function stack frames.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CallGraph {
    /// Function title to `(frame_bytes, qualifier)` from `-fstack-usage`.
    pub frames: BTreeMap<String, (u64, String)>,
    /// Directed call edges `(caller, callee)`.
    pub edges: BTreeSet<(String, String)>,
}

/// Worst-case stack along the call graph from one entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathClosure {
    pub entry: String,
    pub bytes: u64,
    pub path: Vec<String>,
}

fn quoted_after<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let start = line.find(key)? + key.len();
    let rest = &line[start..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

fn is_unbounded_dynamic(qualifier: &str) -> bool {
    qualifier.contains("dynamic") && !qualifier.contains("bounded")
}

fn sanitize_receipt_inline(raw: &str) -> String {
    crate::scrub_terminal_text(raw, 256, false)
        .replace(['\n', '\r', '\t'], " ")
        .replace(['`', '|'], "")
}

/// Parses one GCC `-fcallgraph-info=su` VCG file and merges it into `graph`.
pub fn merge_callgraph_ci(graph: &mut CallGraph, text: &str) {
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("node:") {
            let (Some(title), Some(label)) = (
                quoted_after(line, "title: \""),
                quoted_after(line, "label: \""),
            ) else {
                continue;
            };
            let Some(last) = label.rsplit("\\n").next() else {
                continue;
            };
            let Some((num, rest)) = last.split_once(" bytes (") else {
                continue;
            };
            let Ok(bytes) = num.trim().parse::<u64>() else {
                continue;
            };
            let qualifier = rest.trim_end_matches(')').to_owned();
            let entry = graph
                .frames
                .entry(title.to_owned())
                .or_insert_with(|| (bytes, qualifier.clone()));
            let prev_bytes = entry.0;
            let next_dynamic = is_unbounded_dynamic(&qualifier);
            let cur_dynamic = is_unbounded_dynamic(&entry.1);
            entry.0 = prev_bytes.max(bytes);
            if next_dynamic || (!cur_dynamic && bytes > prev_bytes) {
                entry.1 = qualifier;
            }
        } else if line.starts_with("edge:")
            && let (Some(src), Some(dst)) = (
                quoted_after(line, "sourcename: \""),
                quoted_after(line, "targetname: \""),
            )
        {
            graph.edges.insert((src.to_owned(), dst.to_owned()));
        }
    }
}

fn adjacency(graph: &CallGraph) -> BTreeMap<&str, Vec<&str>> {
    let mut adj: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for name in graph.frames.keys() {
        adj.entry(name.as_str()).or_default();
    }
    for (src, dst) in &graph.edges {
        adj.entry(src.as_str()).or_default().push(dst.as_str());
        adj.entry(dst.as_str()).or_default();
    }
    adj
}

/// Returns each recursive SCC (cycle) of the call graph, members sorted. Iterative Tarjan.
pub fn recursive_sccs(graph: &CallGraph) -> Vec<Vec<String>> {
    let adj = adjacency(graph);
    let names: Vec<&str> = adj.keys().copied().collect();
    let id: BTreeMap<&str, usize> = names.iter().enumerate().map(|(i, n)| (*n, i)).collect();
    let succ: Vec<Vec<usize>> = names
        .iter()
        .map(|n| adj[n].iter().filter_map(|d| id.get(d).copied()).collect())
        .collect();
    let n = names.len();
    let mut index = vec![usize::MAX; n];
    let mut low = vec![0usize; n];
    let mut on_stack = vec![false; n];
    let mut stack = Vec::new();
    let mut next = 0usize;
    let mut out = Vec::new();
    for root in 0..n {
        if index[root] != usize::MAX {
            continue;
        }
        let mut work = vec![(root, 0usize)];
        index[root] = next;
        low[root] = next;
        next += 1;
        stack.push(root);
        on_stack[root] = true;
        while let Some(&(v, e)) = work.last() {
            if let Some(&w) = succ[v].get(e) {
                if let Some(top) = work.last_mut() {
                    top.1 += 1;
                }
                if index[w] == usize::MAX {
                    index[w] = next;
                    low[w] = next;
                    next += 1;
                    stack.push(w);
                    on_stack[w] = true;
                    work.push((w, 0));
                } else if on_stack[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            work.pop();
            if let Some(&(p, _)) = work.last() {
                low[p] = low[p].min(low[v]);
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
                if scc.len() > 1 || succ[v].contains(&v) {
                    let mut members: Vec<String> =
                        scc.iter().map(|&i| names[i].to_owned()).collect();
                    members.sort();
                    out.push(members);
                }
            }
        }
    }
    out.sort();
    out
}

/// Computes the worst-case stack path from `entry`. Fails on cycles, missing frames,
/// unbounded dynamic frames, and indirect calls reachable from `entry`.
pub fn worst_case_path(graph: &CallGraph, entry: &str) -> Result<PathClosure, String> {
    let cycles = recursive_sccs(graph);
    if !cycles.is_empty() {
        let list: Vec<String> = cycles.iter().map(|c| c.join(" -> ")).collect();
        return Err(format!(
            "Recursive call cycle in the RP2350 build: {}.",
            list.join("; ")
        ));
    }
    let adj = adjacency(graph);
    if !adj.contains_key(entry) {
        return Err(format!("Entry '{entry}' is not in the call graph."));
    }
    // Post-order DFS (iterative) over the DAG reachable from `entry`.
    let mut best: BTreeMap<&str, (u64, Option<&str>)> = BTreeMap::new();
    let mut work: Vec<(&str, bool)> = vec![(entry, false)];
    while let Some((node, expanded)) = work.pop() {
        if best.contains_key(node) {
            continue;
        }
        if node == INDIRECT_CALL {
            return Err(format!(
                "Indirect call reachable from '{entry}'; the stack has no static bound."
            ));
        }
        let callees = adj.get(node).map(Vec::as_slice).unwrap_or(&[]);
        if !expanded {
            work.push((node, true));
            for &c in callees {
                if !best.contains_key(c) {
                    work.push((c, false));
                }
            }
            continue;
        }
        let Some((frame, qualifier)) = graph.frames.get(node) else {
            return Err(format!(
                "Function '{node}' has no -fstack-usage frame; the link is not closed."
            ));
        };
        if is_unbounded_dynamic(qualifier) {
            return Err(format!(
                "Function '{node}' has an unbounded dynamic stack frame."
            ));
        }
        let mut pick: Option<(u64, &str)> = None;
        for &c in callees {
            if let Some(&(cost, _)) = best.get(c)
                && pick.is_none_or(|(b, bn)| cost > b || (cost == b && c < bn))
            {
                pick = Some((cost, c));
            }
        }
        let total = frame.saturating_add(pick.map_or(0, |p| p.0));
        best.insert(node, (total, pick.map(|p| p.1)));
    }
    let mut path = Vec::new();
    let mut cursor = Some(entry);
    while let Some(n) = cursor {
        path.push(n.to_owned());
        cursor = best.get(n).and_then(|b| b.1);
    }
    Ok(PathClosure {
        entry: entry.to_owned(),
        bytes: best.get(entry).map_or(0, |b| b.0),
        path,
    })
}

/// Berkeley `size` totals for one ELF.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SizeTotals {
    pub text: u64,
    pub data: u64,
    pub bss: u64,
}

/// Parses Berkeley `arm-none-eabi-size` output for one file.
pub fn parse_size_totals(size_text: &str) -> Option<SizeTotals> {
    let line = size_text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .nth(1)?;
    let cols: Vec<u64> = line
        .split_whitespace()
        .take(3)
        .map(str::parse::<u64>)
        .collect::<Result<_, _>>()
        .ok()?;
    match cols.as_slice() {
        [text, data, bss] => Some(SizeTotals {
            text: *text,
            data: *data,
            bss: *bss,
        }),
        _ => None,
    }
}

/// Inputs for one rendered receipt.
pub struct ReceiptInputs<'a> {
    pub version: &'a str,
    pub toolchain: &'a str,
    pub probe: &'a str,
    pub graph: &'a CallGraph,
    pub size: SizeTotals,
    pub nm_text: &'a str,
}

/// Evaluates the closure and renders the Markdown receipt. Returns `(pass, markdown)`.
pub fn render_receipt(inputs: &ReceiptInputs<'_>) -> Result<(bool, String), String> {
    let cycles = recursive_sccs(inputs.graph);
    let core0 = worst_case_path(inputs.graph, CORE0_ENTRY)?;
    let core1 = worst_case_path(inputs.graph, CORE1_ENTRY)?;
    let forbidden = check_forbidden_symbols(inputs.nm_text);
    let data_bss = inputs.size.data.saturating_add(inputs.size.bss);
    let total = core0
        .bytes
        .saturating_add(core1.bytes)
        .saturating_add(data_bss)
        .saturating_add(DUAL_ISR_BYTES)
        .saturating_add(CRYPTO_ARENA_BYTES);
    let pass = cycles.is_empty() && forbidden.is_empty() && total <= RP2350_LIMIT_BYTES;
    let version = inputs.version;
    let mut md = String::new();
    let _ = writeln!(md, "# RP2350 Post-Link SRAM Receipt (`G5`)\n");
    let _ = writeln!(md, "* **Author:** Sarvex ☠ Jatasra (`sarvex@tantrh.com`)");
    let _ = writeln!(md, "* **Version:** `{version}`");
    let _ = writeln!(
        md,
        "* **Status:** Generated by `cargo xtask bench sram --receipt` (do not edit by hand)"
    );
    let _ = writeln!(md, "* **Standard:** ASD-STE100 Issue 9\n");
    let _ = writeln!(
        md,
        "This receipt records the post-link static SRAM closure of `{}` for `G5`.\n",
        inputs.probe
    );
    let _ = writeln!(md, "## Result\n");
    let _ = writeln!(md, "| Field | Value |");
    let _ = writeln!(md, "| :--- | :--- |");
    let _ = writeln!(
        md,
        "| Verdict | **{}** |",
        if pass { "PASS" } else { "FAIL" }
    );
    let _ = writeln!(
        md,
        "| Toolchain | `{}` |",
        sanitize_receipt_inline(inputs.toolchain)
    );
    let _ = writeln!(
        md,
        "| Flags | `{}` |",
        GCC_FLAGS[..GCC_FLAGS.len() - 2].join(" ")
    );
    let _ = writeln!(
        md,
        "| Link | `-nostdlib -nostartfiles -Wl,--gc-sections -Wl,--no-undefined -Wl,-e,{RESET_ENTRY}` |"
    );
    let _ = writeln!(
        md,
        "| Link map `.text` / `.data` / `.bss` | `{} / {} / {} B` |",
        inputs.size.text, inputs.size.data, inputs.size.bss
    );
    let _ = writeln!(
        md,
        "| Core 0 worst-case stack (`{CORE0_ENTRY}`) | `{} B` |",
        core0.bytes
    );
    let _ = writeln!(
        md,
        "| Core 1 worst-case stack (`{CORE1_ENTRY}`) | `{} B` |",
        core1.bytes
    );
    let _ = writeln!(md, "| Dual ISR reserve | `{DUAL_ISR_BYTES} B` |");
    let _ = writeln!(md, "| Crypto arena reserve | `{CRYPTO_ARENA_BYTES} B` |");
    let _ = writeln!(
        md,
        "| Total static SRAM | `{total} / {RP2350_LIMIT_BYTES} B` |"
    );
    let _ = writeln!(md, "| Recursive cycles | `{}` |", cycles.len());
    let _ = writeln!(
        md,
        "| Heap symbols | `{}` |\n",
        if forbidden.is_empty() {
            "none".to_owned()
        } else {
            forbidden.join(", ")
        }
    );
    let _ = writeln!(
        md,
        "The `.bss` total holds the `SpscRing` storage, so the receipt does not add the ring a second time.\n"
    );
    let _ = writeln!(md, "## Worst-Case Call Paths\n");
    for c in [&core0, &core1] {
        let _ = writeln!(
            md,
            "* `{}`: `{} B` along `{}`.",
            c.entry,
            c.bytes,
            c.path.join(" -> ")
        );
    }
    let _ = writeln!(md, "\n## Per-Function Stack Frames (`.su`)\n");
    let _ = writeln!(md, "| Function | Frame | Qualifier |");
    let _ = writeln!(md, "| :--- | ---: | :--- |");
    for (name, (bytes, qual)) in &inputs.graph.frames {
        let _ = writeln!(md, "| `{name}` | `{bytes} B` | `{qual}` |");
    }
    let _ = writeln!(md, "\n## Call Edges\n");
    for (src, dst) in &inputs.graph.edges {
        let _ = writeln!(md, "* `{src}` -> `{dst}`");
    }
    Ok((pass, md))
}

fn run_tool(cmd: &mut Command, what: &str) -> Result<String, String> {
    let out = cmd
        .output()
        .map_err(|e| format!("failed spawning {what}: {e}"))?;
    if !out.status.success() {
        let snippet = crate::scrub_terminal_text(&String::from_utf8_lossy(&out.stderr), 2048, true);
        return Err(format!("{what} failed: {snippet}"));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn find_tool(name: &str) -> Result<PathBuf, String> {
    crate::g2::find_in_path(name).ok_or_else(|| {
        format!("{name} not found; the G5 receipt needs the arm-none-eabi toolchain.")
    })
}

/// Runs the full emit, compile, link, and closure pipeline and writes the receipt.
pub fn run(repo_root: &Path, args: &[String]) -> Result<(), String> {
    let mut receipt: Option<PathBuf> = None;
    let mut srx_sn: Option<PathBuf> = None;
    let mut i = 0usize;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "--receipt" | "--srx-sn" => {
                let val = crate::bench::next_flag_value(args, &mut i, flag)?;
                let slot = if flag == "--receipt" {
                    crate::bench::validate_bench_output_path(flag, &val)?;
                    &mut receipt
                } else {
                    crate::bench::validate_bench_input_path(flag, &val)?;
                    &mut srx_sn
                };
                if slot.is_some() {
                    return Err(format!("Duplicate sram flag: '{flag}'"));
                }
                *slot = Some(crate::bench::resolve_input_path(repo_root, &val));
            }
            other => {
                return Err(format!(
                    "Unknown sram --receipt flag: '{}'",
                    crate::scrub_terminal_text(other, 128, false)
                ));
            }
        }
        i += 1;
    }
    let receipt = receipt.ok_or_else(|| "--receipt requires a path.".to_owned())?;
    let gcc = find_tool("arm-none-eabi-gcc")?;
    let nm = find_tool("arm-none-eabi-nm")?;
    let size = find_tool("arm-none-eabi-size")?;
    let srx = crate::bench::locate_or_build_srx_sn(repo_root, srx_sn.as_deref())?;

    let tmp = TempDirGuard::create("rp2350-receipt")?;
    let dir = tmp.path();
    let probe_rel = "probes/rp2350/main.sn";
    run_tool(
        Command::new(&srx)
            .args(["emit-c11", "--profile", "rp2350", "--out-dir"])
            .arg(dir)
            .arg("--abi-dir")
            .arg(dir)
            .arg(repo_root.join(probe_rel)),
        "srx-sn emit-c11 --profile rp2350",
    )?;
    let sources = [
        "probes/rp2350/spsc_harness.c",
        "probes/rp2350/sn_trap_rp2350.c",
        "bench/rp2350/glue.c",
    ];
    let mut units = vec!["main.c".to_owned()];
    for rel in sources {
        let src = repo_root.join(rel);
        crate::bench::reject_symlink_or_nonfile(&src)?;
        let name = src
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("bad source path '{rel}'"))?
            .to_owned();
        let bytes = crate::read_regular_bytes_capped(&src, MAX_CI_BYTES)
            .map_err(|e| format!("read {rel}: {e}"))?;
        write_atomic_nofollow(&dir.join(&name), &bytes).map_err(|e| format!("copy {rel}: {e}"))?;
        units.push(name);
    }
    let mut objects = Vec::new();
    let mut graph = CallGraph::default();
    for unit in &units {
        let stem = unit.trim_end_matches(".c");
        let obj = format!("{stem}.o");
        run_tool(
            Command::new(&gcc)
                .current_dir(dir)
                .args(GCC_FLAGS)
                .arg(unit)
                .arg("-o")
                .arg(&obj),
            "arm-none-eabi-gcc",
        )?;
        let ci = dir.join(format!("{stem}.ci"));
        let text = crate::bench::read_regular_utf8_capped(&ci, MAX_CI_BYTES)?;
        merge_callgraph_ci(&mut graph, &text);
        objects.push(obj);
    }
    run_tool(
        Command::new(&gcc)
            .current_dir(dir)
            .args([
                "-mcpu=cortex-m33",
                "-mthumb",
                "-nostdlib",
                "-nostartfiles",
                "-Wl,--gc-sections",
                "-Wl,--no-undefined",
                "-Wl,-Map=probe.map",
            ])
            .arg(format!("-Wl,-e,{RESET_ENTRY}"))
            .args(&objects)
            .args(["-o", "probe.elf"]),
        "arm-none-eabi-gcc link",
    )?;
    let size_text = run_tool(
        Command::new(&size).current_dir(dir).arg("probe.elf"),
        "arm-none-eabi-size",
    )?;
    let totals = parse_size_totals(&size_text)
        .ok_or_else(|| "cannot parse arm-none-eabi-size output.".to_owned())?;
    let nm_text = run_tool(
        Command::new(&nm).current_dir(dir).arg("probe.elf"),
        "arm-none-eabi-nm",
    )?;
    let toolchain = crate::bench::run_cmd_first_line(&gcc.to_string_lossy(), &["--version"]);
    let (pass, md) = render_receipt(&ReceiptInputs {
        version: &crate::read_version(repo_root)?,
        toolchain: &toolchain,
        probe: probe_rel,
        graph: &graph,
        size: totals,
        nm_text: &nm_text,
    })?;
    if let Some(parent) = receipt.parent() {
        ensure_real_parent_dir(parent)?;
    }
    write_atomic_nofollow(&receipt, md.as_bytes())?;
    println!(
        "Wrote {} ({}).",
        receipt.display(),
        if pass { "PASS" } else { "FAIL" }
    );
    if pass {
        Ok(())
    } else {
        Err("RP2350 post-link SRAM receipt failed.".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CI_MAIN: &str = r#"graph: { title: "main.c"
node: { title: "sn_core0_step" label: "sn_core0_step\nmain.c:33:9\n16 bytes (static)" }
node: { title: "spsc_push" label: "spsc_push\nmain.c:14:16" shape : ellipse }
edge: { sourcename: "sn_core0_step" targetname: "spsc_push" label: "main.c:45:29" }
node: { title: "sn_core1_drain" label: "sn_core1_drain\nmain.c:83:10\n16 bytes (static)" }
node: { title: "spsc_pop" label: "spsc_pop\nmain.c:13:17" shape : ellipse }
edge: { sourcename: "sn_core1_drain" targetname: "spsc_pop" label: "main.c:118:30" }
}
"#;
    const CI_GLUE: &str = r#"graph: { title: "glue.c"
node: { title: "spsc_push" label: "spsc_push\nglue.c:24:9\n8 bytes (static)" }
node: { title: "spsc_pop" label: "spsc_pop\nglue.c:29:10\n24 bytes (static)" }
}
"#;

    fn sample() -> CallGraph {
        let mut g = CallGraph::default();
        merge_callgraph_ci(&mut g, CI_MAIN);
        merge_callgraph_ci(&mut g, CI_GLUE);
        g
    }

    #[test]
    fn merges_units_and_sums_frames_along_worst_path() -> Result<(), String> {
        let g = sample();
        assert_eq!(g.frames.get("spsc_pop"), Some(&(24, "static".to_owned())));
        assert!(recursive_sccs(&g).is_empty());
        let c0 = worst_case_path(&g, CORE0_ENTRY)?;
        assert_eq!(c0.bytes, 24);
        assert_eq!(c0.path, vec!["sn_core0_step", "spsc_push"]);
        let c1 = worst_case_path(&g, CORE1_ENTRY)?;
        assert_eq!(c1.bytes, 40);
        Ok(())
    }

    #[test]
    fn rejects_recursive_cycle() {
        let mut g = sample();
        g.edges
            .insert(("spsc_pop".to_owned(), "sn_core1_drain".to_owned()));
        assert_eq!(
            recursive_sccs(&g),
            vec![vec!["sn_core1_drain".to_owned(), "spsc_pop".to_owned()]]
        );
        let err = worst_case_path(&g, CORE0_ENTRY).err().unwrap_or_default();
        assert!(err.contains("Recursive call cycle"), "{err}");
        let mut self_loop = sample();
        self_loop
            .edges
            .insert(("spsc_push".to_owned(), "spsc_push".to_owned()));
        assert_eq!(recursive_sccs(&self_loop).len(), 1);
    }

    #[test]
    fn rejects_missing_frames_dynamic_frames_and_indirect_calls() {
        let mut g = CallGraph::default();
        merge_callgraph_ci(&mut g, CI_MAIN);
        let err = worst_case_path(&g, CORE0_ENTRY).err().unwrap_or_default();
        assert!(err.contains("no -fstack-usage frame"), "{err}");

        let mut d = sample();
        d.frames
            .insert("spsc_push".to_owned(), (8, "dynamic".to_owned()));
        assert!(worst_case_path(&d, CORE0_ENTRY).is_err());
        d.frames
            .insert("spsc_push".to_owned(), (8, "dynamic,bounded".to_owned()));
        assert!(worst_case_path(&d, CORE0_ENTRY).is_ok());

        let mut ind = sample();
        ind.edges
            .insert(("spsc_push".to_owned(), INDIRECT_CALL.to_owned()));
        let err = worst_case_path(&ind, CORE0_ENTRY).err().unwrap_or_default();
        assert!(err.contains("Indirect call"), "{err}");
    }

    #[test]
    fn parses_size_totals() {
        let txt = "   text\t   data\t    bss\t    dec\t    hex\tfilename\n    548\t      0\t   8224\t   8772\t   2244\tprobe.elf\n";
        assert_eq!(
            parse_size_totals(txt),
            Some(SizeTotals {
                text: 548,
                data: 0,
                bss: 8224
            })
        );
        assert_eq!(parse_size_totals("garbage"), None);
    }

    #[test]
    fn receipt_passes_clean_graph_and_fails_heap_symbols() -> Result<(), String> {
        let g = sample();
        let size = SizeTotals {
            text: 548,
            data: 0,
            bss: 8224,
        };
        let inputs = ReceiptInputs {
            version: "0.0.1",
            toolchain: "arm-none-eabi-gcc (GCC) 16.2.0",
            probe: "probes/rp2350/main.sn",
            graph: &g,
            size,
            nm_text: "00008000 T sn_core0_step\n",
        };
        let (pass, md) = render_receipt(&inputs)?;
        assert!(pass);
        assert!(md.contains("| Verdict | **PASS** |"));
        assert!(md.contains("* **Standard:** ASD-STE100 Issue 9"));
        let total = 24 + 40 + 8224 + DUAL_ISR_BYTES + CRYPTO_ARENA_BYTES;
        assert!(md.contains(&format!("`{total} / {RP2350_LIMIT_BYTES} B`")));
        let (pass_heap, md_heap) = render_receipt(&ReceiptInputs {
            nm_text: "         U malloc\n",
            ..inputs
        })?;
        assert!(!pass_heap);
        assert!(md_heap.contains("malloc"));
        Ok(())
    }

    #[test]
    fn merge_callgraph_ci_preserves_unbounded_dynamic_across_larger_static_frames() {
        let dyn_ci = "graph: { title: \"a.c\"\nnode: { title: \"sn_core0_step\" label: \"sn_core0_step\\na.c:1:1\\n16 bytes (dynamic)\" }\n}\n";
        let static_ci = "graph: { title: \"b.c\"\nnode: { title: \"sn_core0_step\" label: \"sn_core0_step\\nb.c:1:1\\n64 bytes (static)\" }\n}\n";

        let mut g1 = CallGraph::default();
        merge_callgraph_ci(&mut g1, dyn_ci);
        merge_callgraph_ci(&mut g1, static_ci);
        assert_eq!(g1.frames.get("sn_core0_step").map(|f| f.0), Some(64));
        assert!(worst_case_path(&g1, CORE0_ENTRY).is_err());

        let mut g2 = CallGraph::default();
        merge_callgraph_ci(&mut g2, static_ci);
        merge_callgraph_ci(&mut g2, dyn_ci);
        assert_eq!(g2.frames.get("sn_core0_step").map(|f| f.0), Some(64));
        assert!(worst_case_path(&g2, CORE0_ENTRY).is_err());
    }

    #[test]
    fn run_rejects_and_scrubs_unknown_flag_and_render_sanitizes_toolchain() -> Result<(), String> {
        let err = run(
            Path::new("."),
            &["\x1b[31m\u{202E}SRX-PQC-SK1:canary".to_owned()],
        )
        .err()
        .ok_or_else(|| "expected unknown flag error".to_owned())?;
        assert!(err.contains("[REDACTED:K-INV-12]"), "{err}");
        assert!(!err.contains('\x1b'), "{err}");
        assert!(!err.contains('\u{202E}'), "{err}");
        assert!(!err.contains("canary"), "{err}");

        let g = sample();
        let (_, md) = render_receipt(&ReceiptInputs {
            version: "0.0.1",
            toolchain: "gcc \x1b[31m\u{202E}SRX-PQC-SK1:tc_secret|bad",
            probe: "probes/rp2350/main.sn",
            graph: &g,
            size: SizeTotals {
                text: 1,
                data: 0,
                bss: 0,
            },
            nm_text: "",
        })?;
        assert!(md.contains("[REDACTED:K-INV-12]"), "{md}");
        assert!(!md.contains('\x1b'), "{md}");
        assert!(!md.contains('\u{202E}'), "{md}");
        assert!(!md.contains("tc_secret"), "{md}");

        for (args, expected) in [
            (["--receipt", "../escape.md"], "must not contain '..'"),
            (["--receipt", "a/CON.md"], "invalid path for"),
            (["--receipt", "a/foo:ads"], "invalid path for"),
            (["--receipt", " out.md "], "invalid path for"),
            (["--srx-sn", "-bad"], "invalid path for"),
            (["--srx-sn", "a\\LPT0"], "invalid path for"),
        ] {
            let owned = [args[0].to_owned(), args[1].to_owned()];
            let path_err = run(Path::new("."), &owned)
                .err()
                .ok_or_else(|| format!("expected path error for {args:?}"))?;
            assert!(
                path_err.contains(expected),
                "unexpected error for {args:?}: {path_err}"
            );
        }
        Ok(())
    }
}
