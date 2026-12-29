use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> std::io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "shulni-version-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path)?;
        let fixture = Self(path);
        assert!(
            Command::new("git")
                .args(["init", "--quiet"])
                .current_dir(&fixture.0)
                .status()?
                .success()
        );
        fixture.write("VERSION", "0.0.1\n")?;
        fixture.write(".srx/gates.yaml", "")?;
        fixture.write(".srx/reference-facts.yaml", "version: \"0.0.1\"\n")?;
        fixture.write(
            "Cargo.toml",
            "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"0.0.1\"\nlicense = \"Apache-2.0\"\n",
        )?;
        fixture.write(
            "crates/sn-tool/Cargo.toml",
            "[package]\nname = \"sn-tool\"\nversion = \"0.0.1\"\n\
             [dependencies]\nlocal = { path = \"../sn-tool\", version = \"0.0.1\" }\nremote = \"0.0.1\"\n",
        )?;
        fixture.write(
            "Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"sn-tool\"\nversion = \"0.0.1\"\n\
             \n[[package]]\nname = \"sn-tool\"\nversion = \"0.0.1\"\nsource = \"registry+https://example.invalid\"\n",
        )?;
        fixture.write(
            "stdlib/independent/sn.toml",
            "[package]\nversion = \"0.4.0\"\n",
        )?;
        fixture.write(
            "stdlib/follows/sn.toml",
            "[package]\nversion = \"0.0.1\"\n[dependencies]\nversion = \"0.0.1\"\n",
        )?;
        fixture.write(
            "compiler/srx-sn/sn.toml",
            "[package]\nversion = \"0.0.1\"\n",
        )?;
        fixture.write(
            "guide.md",
            "# Guide\n\n* **Version:** `0.0.1`\n\nHistorical version: `0.0.1`.\n",
        )?;
        fixture.write("CHANGELOG.md", "# Changelog\n\n## [Unreleased]\n")?;
        fixture.write("CHANGELOG.d/README.md", "# Fragments\n")?;
        fixture.write(
            "CHANGELOG.d/20261230-fixture.md",
            "### Added\n\n- Fixture.\n",
        )?;
        Ok(fixture)
    }

    fn write(&self, rel: &str, text: &str) -> std::io::Result<()> {
        let path = self.0.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, text)
    }

    fn read(&self, rel: &str) -> std::io::Result<String> {
        fs::read_to_string(self.0.join(rel))
    }

    fn run(&self, args: &[&str]) -> std::io::Result<Output> {
        Command::new(env!("CARGO_BIN_EXE_sn-xtask"))
            .current_dir(&self.0)
            .args(args)
            .output()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn success(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn prepare_previews_and_applies_only_release_fields() -> std::io::Result<()> {
    let fixture = Fixture::new()?;
    let preview = success(fixture.run(&["release", "prepare", "0.1.0-rc.2", "--dry-run"])?);
    for path in [
        "VERSION",
        "Cargo.lock",
        "guide.md",
        "CHANGELOG.md",
        "CHANGELOG.d/20261230-fixture.md",
    ] {
        assert!(preview.lines().any(|line| line.ends_with(path)), "{path}");
    }
    assert!(!preview.contains("stdlib/independent/sn.toml"));
    assert!(!preview.contains("compiler/srx-sn/sn.toml"));
    assert_eq!(fixture.read("VERSION")?, "0.0.1\n");
    assert!(fixture.0.join("CHANGELOG.d/20261230-fixture.md").is_file());

    success(fixture.run(&["release", "prepare", "0.1.0-rc.2"])?);
    success(fixture.run(&["version", "check"])?);
    assert_eq!(fixture.read("VERSION")?, "0.1.0-rc.2\n");
    let cargo = fixture.read("crates/sn-tool/Cargo.toml")?;
    assert!(cargo.contains("version = \"0.1.0-rc.2\""));
    assert!(cargo.contains("path = \"../sn-tool\", version = \"0.1.0-rc.2\""));
    assert!(cargo.contains("remote = \"0.0.1\""));
    let lock = fixture.read("Cargo.lock")?;
    assert!(lock.contains("version = \"0.1.0-rc.2\""));
    assert!(lock.contains("version = \"0.0.1\"\nsource = "));
    let manifest = fixture.read("stdlib/follows/sn.toml")?;
    assert!(manifest.contains("[package]\n# version follows VERSION\nversion = \"0.1.0-rc.2\""));
    assert!(manifest.contains("[dependencies]\nversion = \"0.0.1\""));
    assert!(fixture.read("compiler/srx-sn/sn.toml")?.contains("0.0.1"));
    let guide = fixture.read("guide.md")?;
    assert!(guide.contains("**Version:** `0.1.0-rc.2`"));
    assert!(guide.contains("Historical version: `0.0.1`"));
    assert!(fixture.read("CHANGELOG.md")?.contains("- Fixture."));
    assert!(!fixture.0.join("CHANGELOG.d/20261230-fixture.md").exists());
    Ok(())
}

#[test]
fn check_reports_drift_and_sync_repairs_it() -> std::io::Result<()> {
    let fixture = Fixture::new()?;
    fixture.write("VERSION", "0.1.0\n")?;
    let check = fixture.run(&["version", "check"])?;
    assert!(!check.status.success());
    assert!(String::from_utf8_lossy(&check.stdout).contains("Cargo.toml"));
    success(fixture.run(&["version", "sync"])?);
    success(fixture.run(&["version", "check"])?);
    assert!(fixture.read(".srx/reference-facts.yaml")?.contains("0.1.0"));
    let path = "stdlib/follows/sn.toml";
    fixture.write(path, &fixture.read(path)?.replace("0.1.0", "0.0.2"))?;
    let check = fixture.run(&["version", "check"])?;
    assert!(!check.status.success());
    assert!(String::from_utf8_lossy(&check.stdout).contains(path));
    Ok(())
}

#[test]
fn invalid_semver_never_writes_version() -> std::io::Result<()> {
    let fixture = Fixture::new()?;
    for invalid in [
        "v0.1.0",
        "01.0.0",
        "1.0",
        "0.1.0-beta.01",
        "0.1.0-rc",
        "18446744073709551615.18446744073709551615.18446744073709551615-rc.1",
    ] {
        assert!(
            !fixture
                .run(&["release", "prepare", invalid])?
                .status
                .success()
        );
        assert_eq!(fixture.read("VERSION")?, "0.0.1\n");
    }
    assert!(
        Path::new(&fixture.0)
            .join("CHANGELOG.d/20261230-fixture.md")
            .is_file()
    );
    Ok(())
}

#[test]
fn cargo_accepts_the_updated_lockfile_without_resolving_again() -> std::io::Result<()> {
    let fixture = Fixture::new()?;
    fixture.write(
        "Cargo.toml",
        "[workspace]\nresolver = \"3\"\nmembers = [\"crates/sn-tool\", \"crates/sn-local\"]\n\
         [workspace.package]\nversion = \"0.0.1\"\n",
    )?;
    fixture.write(
        "crates/sn-tool/Cargo.toml",
        "[package]\nname = \"sn-tool\"\nversion.workspace = true\nedition = \"2024\"\n\
         [dependencies]\nsn-local = { version = \"0.0.1\", path = \"../sn-local\" }\n",
    )?;
    fixture.write(
        "crates/sn-local/Cargo.toml",
        "[package]\nname = \"sn-local\"\nversion.workspace = true\nedition = \"2024\"\n",
    )?;
    fixture.write("crates/sn-tool/src/lib.rs", "")?;
    fixture.write("crates/sn-local/src/lib.rs", "")?;
    let cargo = |args: &[&str]| {
        Command::new(env!("CARGO"))
            .current_dir(&fixture.0)
            .args(args)
            .output()
    };
    success(cargo(&["generate-lockfile", "--offline"])?);
    success(fixture.run(&["release", "prepare", "0.1.0-alpha.1"])?);
    success(cargo(&[
        "metadata",
        "--format-version",
        "1",
        "--offline",
        "--locked",
    ])?);
    Ok(())
}
