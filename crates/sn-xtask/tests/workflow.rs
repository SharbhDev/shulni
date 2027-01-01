use std::fs;
use std::path::Path;

fn workflow(name: &str) -> Result<String, std::io::Error> {
    fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.github/workflows")
            .join(name),
    )
}

#[test]
fn hosted_timing_is_advisory_and_reports_on_each_push() -> Result<(), std::io::Error> {
    let ci = workflow("ci.yml")?;
    let arm64 = workflow("ci-arm64.yml")?;
    let soak = workflow("soak.yml")?;
    for required in [&ci, &arm64, &soak] {
        for line in required.lines().filter(|line| line.contains("cargo test")) {
            assert!(!line.contains("--test ct_g17_2"), "{line}");
            if line.contains("ten_thousand_loc") {
                assert!(line.contains("--skip ten_thousand_loc"), "{line}");
            }
        }
    }
    assert!(ci.contains(
        r#"cargo test --workspace "--" --skip selfhost_stage2_host_compiles_full_compiler_lpce_and_matches_stage1 --skip ten_thousand_loc"#
    ));
    assert!(ci.contains(
        "cargo test --manifest-path tests/compiler/Cargo.toml -- --skip ten_thousand_loc"
    ));
    assert!(arm64.contains(
        "cargo test --workspace -- --skip selfhost_stage2_host_compiles_full_compiler_lpce_and_matches_stage1 --skip ten_thousand_loc"
    ));
    assert!(soak.contains("cargo test --release -p srx-sn -- --skip ten_thousand_loc"));

    let timing = workflow("timing.yml")?;
    for expected in [
        "\n  push:\n    branches: ['**']\n",
        "\n    continue-on-error: true\n",
        "cargo test --release -p srx-sn --test conformance ten_thousand_loc",
        "cargo test --manifest-path tests/compiler/Cargo.toml --test gates_conformance ten_thousand_loc",
        "--test ct_g17_2 \"--\" --ignored --nocapture --test-threads=1",
        "steps.conformance.outcome",
        "steps.gcc.outcome",
        "steps.compiler_cli.outcome",
        "steps.g17_2.outcome",
        "$GITHUB_STEP_SUMMARY",
    ] {
        assert!(timing.contains(expected), "missing {expected:?}");
    }
    Ok(())
}
