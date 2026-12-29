use srx_sn::{frontend, ir};

#[test]
fn tier0_visits_each_function_once_and_checks_each_scc_once() -> Result<(), String> {
    let source = "\
fn cycle_a() -> U32 ! {} { cycle_b() }
fn cycle_b() -> U32 ! {} { cycle_a() }
fn left() -> U32 ! {} { cycle_a() }
fn right() -> U32 ! {} { cycle_b() }
pub fn root() -> U32 ! {} { left() + right() }
";
    let module = frontend::parse_module("scc_memo.sn", source).map_err(|e| format!("{e:?}"))?;
    let result = ir::lower_and_check(&module, source).map_err(|e| format!("{e:?}"))?;
    assert_eq!(result.functions.len(), 5);
    assert_eq!(result.scc_function_visits, result.functions.len());

    // The Tier 0 checker emits one summary at the end of each SCC check.
    let mut checked: Vec<_> = result
        .scc_summaries
        .iter()
        .map(|scc| scc.members.iter().map(String::as_str).collect::<Vec<_>>())
        .collect();
    checked.sort_unstable();
    assert_eq!(
        checked,
        [
            vec!["cycle_a", "cycle_b"],
            vec!["left"],
            vec!["right"],
            vec!["root"]
        ]
    );
    Ok(())
}
