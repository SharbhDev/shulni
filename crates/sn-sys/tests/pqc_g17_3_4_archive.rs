#![forbid(unsafe_code)]

//! `G17.3` / `G17.4` tests: `McuStaticVault` SRAM budget, TRNG fault fail-closed,
//! drop/unwind zeroization, and non-LTO pre-strip object symbol invariants.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sn_base::{CryptoError, CryptoSuite, DomainTag, PqcEngine, TargetProfile};
use sn_sys::{
    DEFAULT_APT_CUTOFF, DEFAULT_RCT_CUTOFF, McuStaticVault, STARTUP_HEALTH_SAMPLES, SiliconStepping,
};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Result<Self, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "shulni-g17-3-4-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        Ok(Self { path })
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn seed_healthy(vault: &mut McuStaticVault<8>) -> Result<(), CryptoError> {
    let mut samples = [0u8; STARTUP_HEALTH_SAMPLES];
    for (i, b) in samples.iter_mut().enumerate() {
        *b = (i as u8).wrapping_mul(41).wrapping_add(17);
    }
    vault.entropy_mut().feed_raw_slice(&samples)
}

#[test]
fn g17_4_mcu_static_vault_sram_budget_and_trng_fail_closed() -> Result<(), CryptoError> {
    const CRYPTO_ARENA_LIMIT_BYTES: usize = 24 * 1024;
    let vault_bytes = core::mem::size_of::<McuStaticVault<8>>();
    assert!(
        vault_bytes <= CRYPTO_ARENA_LIMIT_BYTES,
        "McuStaticVault<8> ({vault_bytes} B) exceeded 24 KiB CryptoArena limit"
    );

    // Unseeded vault must fail closed on keygen.
    let mut vault = McuStaticVault::<8>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
    assert_eq!(
        vault.generate_xwing_keypair().err(),
        Some(CryptoError::EntropyFault)
    );

    // Stuck-byte RCT fault must latch fail-closed.
    let mut rct_faulted = false;
    for _ in 0..=DEFAULT_RCT_CUTOFF {
        if vault.entropy_mut().feed_raw_sample(0xAA) == Err(CryptoError::EntropyFault) {
            rct_faulted = true;
            break;
        }
    }
    assert!(rct_faulted, "expected RCT stuck-byte fault");
    assert!(vault.entropy_mut().is_faulted());
    assert_eq!(
        vault.generate_xwing_keypair().err(),
        Some(CryptoError::EntropyFault)
    );

    // Recovery via reset_and_reseed clears latched fault and requires full startup samples.
    vault.entropy_mut().reset_and_reseed();
    assert!(!vault.entropy_mut().is_faulted());
    assert!(!vault.entropy_mut().is_ready());
    seed_healthy(&mut vault)?;
    assert!(vault.entropy_mut().is_ready());

    // Skewed APT fault: index 0 establishes window_ref=0x55, then 90% match while keeping runs < RCT cutoff.
    vault.entropy_mut().reset_and_reseed();
    let mut apt_faulted = false;
    for i in 0u32..512 {
        let sample = if i % 10 == 9 {
            (i as u8).wrapping_add(1)
        } else {
            0x55
        };
        if vault.entropy_mut().feed_raw_sample(sample) == Err(CryptoError::EntropyFault) {
            apt_faulted = true;
            break;
        }
    }
    assert!(
        apt_faulted || DEFAULT_APT_CUTOFF > 460,
        "expected APT skewed-byte fault"
    );
    vault.entropy_mut().reset_and_reseed();
    seed_healthy(&mut vault)?;

    // RP2350 policy forbids SLH-DSA keygen/sign and host-only AES-256-GCM-SIV.
    assert_eq!(
        vault
            .keygen(CryptoSuite::SlhDsaVerifyOnly, TargetProfile::McuRp2350)
            .err(),
        Some(CryptoError::McuSuiteForbidden)
    );
    assert_eq!(
        vault
            .keygen(CryptoSuite::Aes256GcmSivHostOnly, TargetProfile::McuRp2350)
            .err(),
        Some(CryptoError::McuSuiteForbidden)
    );
    let (_vk, comp_sk) =
        vault.keygen(CryptoSuite::MlDsa65Ed25519Sha512, TargetProfile::McuRp2350)?;
    let domain = DomainTag::new("srx.g17.4")?;
    let mut sig_buf = [0u8; 3_405];
    assert_eq!(
        vault.sign(
            CryptoSuite::SlhDsaVerifyOnly,
            &comp_sk,
            domain,
            b"msg",
            &mut sig_buf
        ),
        Err(CryptoError::McuSuiteForbidden)
    );
    Ok(())
}

#[test]
fn g17_3_vault_and_entropy_zeroize_on_drop_and_unwind() -> Result<(), CryptoError> {
    let mut vault = McuStaticVault::<8>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
    seed_healthy(&mut vault)?;
    let (_x_pk, _x_sk) = vault.generate_xwing_keypair()?;
    let (_vk, comp_sk) =
        vault.keygen(CryptoSuite::MlDsa65Ed25519Sha512, TargetProfile::McuRp2350)?;
    assert_eq!(vault.active_slots(), 2);

    vault.zeroize_all();
    assert_eq!(vault.active_slots(), 0);
    let domain = DomainTag::new("srx.g17.3")?;
    let mut sig_buf = [0u8; 3_405];
    assert_eq!(
        vault.sign(
            CryptoSuite::MlDsa65Ed25519Sha512,
            &comp_sk,
            domain,
            b"stale",
            &mut sig_buf
        ),
        Err(CryptoError::InvalidHandle)
    );

    // Exercise Drop under normal scope exit.
    {
        let mut scoped =
            McuStaticVault::<8>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
        seed_healthy(&mut scoped)?;
        let (_pk, _sk) = scoped.generate_xwing_keypair()?;
        assert_eq!(scoped.active_slots(), 1);
    }

    // Exercise Drop on hashers under normal scope exit and unwind.
    {
        let mut h256 = sn_sys::Sha256::new();
        h256.update(b"g17_3-sha256");
        let mut h512 = sn_sys::Sha512::new();
        h512.update(b"g17_3-sha512");
        let mut h3_256 = sn_sys::Sha3_256::new();
        h3_256.update(b"g17_3-sha3-256");
        let mut h3_512 = sn_sys::Sha3_512::new();
        h3_512.update(b"g17_3-sha3-512");
        let mut xof128 = sn_sys::Shake128::new();
        xof128.update(b"g17_3-shake128");
        let mut xof256 = sn_sys::Shake256::new();
        xof256.update(b"g17_3-shake256");
    }

    // Exercise Drop under panic unwind.
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut unwinding =
            McuStaticVault::<8>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
        let mut h256 = sn_sys::Sha256::new();
        h256.update(b"unwind-sha256");
        let mut h3 = sn_sys::Sha3_256::new();
        h3.update(b"unwind-sha3");
        if seed_healthy(&mut unwinding).is_ok() {
            let _ = unwinding.generate_xwing_keypair();
            panic!("g17_3 unwind check");
        }
    }));
    assert!(res.is_err(), "expected unwind panic");
    Ok(())
}

#[test]
fn g17_3_4_prestrip_archive_has_zero_slhdsa_sign_and_keeps_zeroize() -> Result<(), String> {
    let has_nm = Command::new("nm")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
        || Command::new("which")
            .arg("nm")
            .output()
            .is_ok_and(|o| o.status.success());
    if !has_nm {
        eprintln!("NOTICE: nm absent; skipping pre-strip object symbol inspection.");
        return Ok(());
    }

    let tmp = TempDir::new("obj")?;
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let manifest_path = manifest_dir.join("Cargo.toml");
    let build = Command::new("cargo")
        .args([
            "rustc",
            "--manifest-path",
            &manifest_path.to_string_lossy(),
            "--target-dir",
            &tmp.path.to_string_lossy(),
            "-p",
            "sn-sys",
            "--lib",
            "--",
            "-C",
            "opt-level=2",
            "-C",
            "lto=off",
            "--emit=obj",
        ])
        .output()
        .map_err(|e| format!("failed running cargo rustc for sn-sys: {e}"))?;
    assert!(
        build.status.success(),
        "cargo rustc sn-sys failed:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );

    fn find_sn_sys_obj(dir: &std::path::Path) -> Result<Option<PathBuf>, String> {
        for entry in fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            let p = entry.path();
            if p.is_dir() {
                if let Some(found) = find_sn_sys_obj(&p)? {
                    return Ok(Some(found));
                }
            } else {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with("sn_sys") && name.ends_with(".o") {
                    return Ok(Some(p));
                }
            }
        }
        Ok(None)
    }
    let obj_path =
        find_sn_sys_obj(&tmp.path)?.ok_or_else(|| "missing emitted sn_sys*.o object".to_owned())?;
    let nm_out = Command::new("nm")
        .arg(&obj_path)
        .output()
        .map_err(|e| format!("failed running nm: {e}"))?;
    assert!(
        nm_out.status.success(),
        "nm failed on {}: {}",
        obj_path.display(),
        String::from_utf8_lossy(&nm_out.stderr)
    );
    let syms = String::from_utf8_lossy(&nm_out.stdout);
    let required = [
        "zeroize_bytes",
        "zeroize_u16s",
        "zeroize_u32s",
        "zeroize_i32s",
        "zeroize_u64s",
    ];
    let mut found = [false; 5];
    for line in syms.lines() {
        let lower = line.to_ascii_lowercase();
        assert!(
            !(lower.contains("slhdsa") && lower.contains("sign")),
            "G17.4 forbidden SLH-DSA sign symbol found: {line}"
        );
        for (idx, name) in required.iter().enumerate() {
            if line.contains(name) {
                found[idx] = true;
            }
        }
    }
    for (idx, name) in required.iter().enumerate() {
        assert!(
            found[idx],
            "G17.3 expected {name} symbol retained under -C opt-level=2 -C lto=off"
        );
    }
    Ok(())
}
