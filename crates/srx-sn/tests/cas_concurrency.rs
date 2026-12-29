//! `G15` concurrent `@fn:k` conflict receipt (issue #339).
//!
//! Many writers race on the same lease. Exactly one writer per round commits; every other
//! writer fails closed with a stale-handle error (library) or exit code `2` (CLI), and the
//! target file always equals exactly one complete candidate.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use srx_sn::cas::{self, CasError, PatchOp, Sidecar};
use srx_sn::{CompileConfig, check_source};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

const SRC: &str = "fn keep(x: U64) -> U64 ! {} { x }\npub fn hot(x: U64) -> U64 ! {} { x + 0 }\n";
const THREADS: usize = 8;
const ROUNDS: usize = 25;
const PROCESSES: usize = 4;
const PROCESS_ROUNDS: usize = 5;

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Result<Self, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "shulni-cas-race-{label}-{}-{nanos}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        Ok(Self(path))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn candidate(i: usize) -> String {
    format!("pub fn hot(x: U64) -> U64 ! {{}} {{ x + {} }}", i + 1)
}

fn index(path: &Path, cache: &Path, epoch: u64) -> Result<Sidecar, String> {
    let src = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let module = check_source(&path.display().to_string(), &src).map_err(|e| format!("{e:?}"))?;
    let sidecar = cas::build_sidecar(&module, &src, epoch);
    cas::write_sidecar(cache, &sidecar, cas::MAX_CACHE_BYTES)?;
    Ok(sidecar)
}

fn op_for(sidecar: &Sidecar, path: &Path, content: String) -> Result<PatchOp, String> {
    let lease = sidecar
        .functions
        .iter()
        .find(|f| f.name == "hot")
        .ok_or("missing hot lease")?;
    Ok(PatchOp {
        target_file: path.to_path_buf(),
        handle: lease.handle.clone(),
        expect_body_hash: lease.body_hash.clone(),
        expect_sig_hash: lease.sig_hash.clone(),
        expect_file_hash: sidecar.file_hash.clone(),
        start_byte: None,
        end_byte: None,
        new_content: content,
    })
}

/// Asserts the file equals the base with `hot` replaced by exactly one candidate.
fn assert_single_winner(path: &Path, base: &str, candidates: &[String]) -> Result<usize, String> {
    let now = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let base_hot = "pub fn hot(x: U64) -> U64 ! {} { x + 0 }";
    let winners: Vec<usize> = candidates
        .iter()
        .enumerate()
        .filter(|(_, c)| now == base.replacen(base_hot, c, 1))
        .map(|(i, _)| i)
        .collect();
    if winners.len() != 1 {
        return Err(format!(
            "expected one complete winner, got {winners:?}: {now}"
        ));
    }
    check_source(&path.display().to_string(), &now).map_err(|e| format!("{e:?}"))?;
    Ok(winners[0])
}

#[test]
fn concurrent_threads_on_same_handle_fail_closed_every_round() -> Result<(), String> {
    let dir = TempDir::new("threads")?;
    let path = fs::canonicalize({
        let p = dir.0.join("hot.sn");
        fs::write(&p, SRC).map_err(|e| e.to_string())?;
        p
    })
    .map_err(|e| e.to_string())?;
    let cache = dir.0.join("cache");
    let mut stale_total = 0usize;
    for round in 0..ROUNDS {
        fs::write(&path, SRC).map_err(|e| e.to_string())?;
        let sidecar = index(&path, &cache, 1 + round as u64)?;
        let sidecars = Arc::new(BTreeMap::from([(path.clone(), sidecar.clone())]));
        let barrier = Arc::new(Barrier::new(THREADS));
        let candidates: Vec<String> = (0..THREADS).map(candidate).collect();
        let mut joins = Vec::with_capacity(THREADS);
        for c in &candidates {
            let op = op_for(&sidecar, &path, c.clone())?;
            let (cache, sidecars, barrier) = (cache.clone(), sidecars.clone(), barrier.clone());
            joins.push(thread::spawn(move || {
                barrier.wait();
                cas::apply_batch_patch_with_config(
                    &cache,
                    &sidecars,
                    &[op],
                    true,
                    &CompileConfig::default(),
                )
            }));
        }
        let mut ok = 0usize;
        for j in joins {
            match j.join().map_err(|_| "writer thread panicked".to_owned())? {
                Ok(()) => ok += 1,
                Err(CasError::StaleHandle(_)) => stale_total += 1,
                Err(other) => return Err(format!("round {round}: non-stale failure {other:?}")),
            }
        }
        assert_eq!(ok, 1, "round {round}: exactly one writer must commit");
        assert_single_winner(&path, SRC, &candidates)?;
    }
    assert_eq!(
        stale_total,
        ROUNDS * (THREADS - 1),
        "100% of conflicts fail closed"
    );
    Ok(())
}

#[test]
fn concurrent_cli_processes_on_same_handle_fail_closed_every_round() -> Result<(), String> {
    let dir = TempDir::new("procs")?;
    let path = dir.0.join("hot.sn");
    fs::write(&path, SRC).map_err(|e| e.to_string())?;
    let path = fs::canonicalize(&path).map_err(|e| e.to_string())?;
    let cache = dir.0.join("cache");
    let candidates: Vec<String> = (0..PROCESSES).map(candidate).collect();
    let mut patch_files = Vec::with_capacity(PROCESSES);
    for (i, c) in candidates.iter().enumerate() {
        let p = dir.0.join(format!("patch{i}.sn"));
        fs::write(&p, c).map_err(|e| e.to_string())?;
        patch_files.push(p);
    }
    for round in 0..PROCESS_ROUNDS {
        fs::write(&path, SRC).map_err(|e| e.to_string())?;
        let epoch = 100 + round as u64;
        let sidecar = index(&path, &cache, epoch)?;
        let handle = op_for(&sidecar, &path, String::new())?.handle;
        // Spawn every writer before waiting on any, so the processes race on `.lock`.
        let mut spawned = Vec::with_capacity(PROCESSES);
        for pf in &patch_files {
            spawned.push(
                Command::new(env!("CARGO_BIN_EXE_srx-sn"))
                    .arg("cas-patch")
                    .arg("--cache-dir")
                    .arg(&cache)
                    .args(["--epoch", &epoch.to_string()])
                    .arg("--target")
                    .arg(&path)
                    .args(["--handle", &handle])
                    .arg("--patch-file")
                    .arg(pf)
                    .arg("--lock-contracts")
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .map_err(|e| e.to_string())?,
            );
        }
        let mut codes = Vec::with_capacity(PROCESSES);
        for mut child in spawned {
            codes.push(child.wait().map_err(|e| e.to_string())?.code());
        }
        let ok = codes.iter().filter(|c| **c == Some(0)).count();
        let stale = codes.iter().filter(|c| **c == Some(2)).count();
        assert_eq!(
            (ok, stale),
            (1, PROCESSES - 1),
            "round {round}: exit codes {codes:?}"
        );
        assert_single_winner(&path, SRC, &candidates)?;
    }
    Ok(())
}
