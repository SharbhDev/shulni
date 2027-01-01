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

#[test]
fn remaining_c11_identities_are_advisory_linux_probe_receipts() -> Result<(), std::io::Error> {
    let receipts = workflow("c11-toolchains.yml")?;
    for required in ["ci.yml", "ci-arm64.yml"] {
        assert!(!workflow(required)?.contains("c11-toolchains.yml"));
    }
    assert!(!receipts.contains("macos-"));
    for expected in [
        "\n  push:\n    branches: [main]\n",
        "\n  workflow_dispatch:\n",
        "\n    continue-on-error: true\n",
        "\n      fail-fast: false\n",
        "target: aarch64-unknown-linux-gnu\n            runner: ubuntu-24.04-arm",
        "target: thumbv8m.main-none-eabi\n            runner: ubuntu-24.04",
        "target: riscv32imac-unknown-none-elf\n            runner: ubuntu-24.04",
        "name: c-toolchains-${{ matrix.target }}",
        "sha256sum --check --strict",
        "sha256sum \"$cc\"",
    ] {
        assert!(receipts.contains(expected), "missing {expected:?}");
    }
    let emit = "emit-c11 --profile";
    let compile = "\"$cc\" -std=c11 -pedantic-errors -Werror";
    let upload = "uses: actions/upload-artifact@";
    assert!(receipts.split_once(emit).is_some_and(|(_, after_emit)| {
        after_emit
            .split_once(compile)
            .is_some_and(|(_, after_compile)| after_compile.contains(upload))
    }));
    Ok(())
}
