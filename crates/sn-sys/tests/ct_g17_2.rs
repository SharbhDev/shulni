#![forbid(unsafe_code)]

//! Pure-Rust `G17.2` constant-time Welch's t-test (`dudect`-style) verification harness
//! for `sn-sys` (`ADR-0010`).

use core::hint::black_box;
use core::sync::atomic::{Ordering, compiler_fence};
use std::time::Instant;

use sn_base::{
    COMPSIG_RAND_BYTES, CryptoError, Secret, SharedSecret, TargetProfile, XCHACHA20_NONCE_BYTES,
    XCHACHA20_TAG_BYTES, ct_eq_bytes,
};
use sn_sys::{
    CHACHA20_KEY_BYTES, COMPSIG_KEYGEN_SEED_BYTES, COMPSIG_SIGN_RAND_BYTES, ED25519_SEED_BYTES,
    MLDSA65_SIG_BYTES, MLKEM768_ENCAP_SEED_BYTES, MLKEM768_SEED_BYTES, McuStaticVault,
    SiliconStepping, X25519_BASEPOINT, X25519_KEY_BYTES, XWING_ENCAP_SEED_BYTES, XWING_SEED_BYTES,
    compsig_keypair_from_seed64, compsig_sign_deterministic, compsig_verify, ed25519_public_key,
    ed25519_sign, ed25519_verify, mlkem768_decapsulate, mlkem768_encapsulate_deterministic,
    mlkem768_keygen_deterministic, x25519, x25519_mlkem768_client_decap,
    x25519_mlkem768_client_keygen_deterministic, x25519_mlkem768_server_encap_deterministic,
    xchacha20_poly1305_open, xchacha20_poly1305_seal, xwing_combine, xwing_decapsulate,
    xwing_encapsulate_deterministic, xwing_keygen_deterministic,
};

const DEFAULT_SAMPLES_PER_CLASS: usize = 4_000;
const WARMUP_ITERS: usize = 256;
const TRIAL_COUNT: usize = 5;
const T_THRESHOLD: f64 = 4.5;

fn samples_per_class() -> usize {
    std::env::var("SRX_PQC_CT_SAMPLES")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|&n| n >= 200)
        .unwrap_or(DEFAULT_SAMPLES_PER_CLASS)
}

#[derive(Clone, Copy)]
struct XorShift64(u64);

impl XorShift64 {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }
}

/// Welford online mean and variance accumulator (`f64` nanoseconds).
#[derive(Default)]
struct Welford {
    count: u64,
    mean: f64,
    m2: f64,
}

impl Welford {
    fn push(&mut self, value: f64) {
        self.count += 1;
        let n = self.count as f64;
        let delta = value - self.mean;
        self.mean += delta / n;
        let delta2 = value - self.mean;
        self.m2 += delta * delta2;
    }

    fn variance(&self) -> f64 {
        if self.count < 2 {
            0.0
        } else {
            self.m2 / ((self.count - 1) as f64)
        }
    }
}

/// Trims symmetric top/bottom 5% outliers from each class and computes Welch's `t`-statistic.
fn trimmed_welch_t(samples_a: &mut [u64], samples_b: &mut [u64]) -> f64 {
    samples_a.sort_unstable();
    samples_b.sort_unstable();

    let trim_a = samples_a.len() / 20;
    let trim_b = samples_b.len() / 20;
    let slice_a = &samples_a[trim_a..samples_a.len().saturating_sub(trim_a)];
    let slice_b = &samples_b[trim_b..samples_b.len().saturating_sub(trim_b)];

    let mut wa = Welford::default();
    for &x in slice_a {
        wa.push(x as f64);
    }
    let mut wb = Welford::default();
    for &x in slice_b {
        wb.push(x as f64);
    }

    let se2 = wa.variance() / (wa.count.max(1) as f64) + wb.variance() / (wb.count.max(1) as f64);
    if se2 <= 0.0 {
        let diff = wa.mean - wb.mean;
        if diff == 0.0 {
            0.0
        } else {
            diff.signum() * f64::INFINITY
        }
    } else {
        (wa.mean - wb.mean) / se2.sqrt()
    }
}

fn measure_trial_t<S, P, F>(
    seed: u64,
    samples: usize,
    batch: usize,
    state: &mut S,
    mut prepare: P,
    mut op: F,
) -> f64
where
    P: FnMut(&mut S, bool),
    F: FnMut(&mut S),
{
    for i in 0..WARMUP_ITERS {
        prepare(state, (i & 1) == 0);
        op(state);
    }

    let mut rng = XorShift64(seed);
    let mut class_a = Vec::with_capacity(samples);
    let mut class_b = Vec::with_capacity(samples);
    for _ in 0..samples {
        let a_first = rng.next_bool();
        for choose_a in [a_first, !a_first] {
            prepare(state, choose_a);
            compiler_fence(Ordering::SeqCst);
            let start = Instant::now();
            for _ in 0..batch {
                op(state);
            }
            let ns = start.elapsed().as_nanos() as u64;
            compiler_fence(Ordering::SeqCst);
            if choose_a {
                class_a.push(ns);
            } else {
                class_b.push(ns);
            }
        }
    }

    trimmed_welch_t(&mut class_a, &mut class_b)
}

fn median_abs_t<S, P, F>(
    label: &str,
    samples: usize,
    batch: usize,
    state: &mut S,
    mut prepare: P,
    mut op: F,
) -> f64
where
    P: FnMut(&mut S, bool),
    F: FnMut(&mut S),
{
    let mut abs_ts = Vec::with_capacity(TRIAL_COUNT);
    for trial in 0..TRIAL_COUNT {
        let seed = 0x5A17_0000_0001_u64.wrapping_add((trial as u64).wrapping_mul(0x9E37_79B9));
        let t = measure_trial_t(seed, samples, batch, state, &mut prepare, &mut op);
        abs_ts.push(t.abs());
    }
    abs_ts.sort_by(|a, b| a.total_cmp(b));
    let med = abs_ts[TRIAL_COUNT / 2];
    eprintln!(
        "G17.2 {label}: samples={samples} batch={batch} trials={abs_ts:?} median_|t|={med:.3}"
    );
    med
}

#[inline(never)]
fn leaky_early_exit_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0usize;
    while i < a.len() {
        if black_box(a[i]) != black_box(b[i]) {
            return false;
        }
        i += 1;
    }
    true
}

#[test]
fn welch_t_math_identical_and_shifted_distributions() {
    let mut same_a = vec![100u64; 100];
    let mut same_b = vec![100u64; 100];
    assert_eq!(trimmed_welch_t(&mut same_a, &mut same_b), 0.0);

    let mut shift_a: Vec<u64> = (0..200).map(|i| 100 + (i % 5)).collect();
    let mut shift_b: Vec<u64> = (0..200).map(|i| 150 + (i % 5)).collect();
    assert!(trimmed_welch_t(&mut shift_a, &mut shift_b).abs() > T_THRESHOLD);

    // Extreme single-burst outliers inside the outer 5% tails must not trigger false positives.
    let mut noisy_a: Vec<u64> = (0..100).map(|i| 100 + (i % 3)).collect();
    let mut noisy_b: Vec<u64> = (0..100).map(|i| 100 + (i % 3)).collect();
    noisy_a[0] = 1_000_000_000;
    noisy_b[99] = 1;
    assert!(trimmed_welch_t(&mut noisy_a, &mut noisy_b).abs() < 1.0);
}

#[test]
#[ignore = "G17.2 release constant-time Welch t-test; run via cargo test --release -p sn-sys --test ct_g17_2 -- --ignored --nocapture --test-threads=1"]
fn g17_2_positive_control_detects_early_exit_leak() {
    let samples = samples_per_class();
    let mut state = ([0x5Au8; 4096], [0x5Au8; 4096]);

    let med = median_abs_t(
        "positive_control_early_exit",
        samples,
        32,
        &mut state,
        |(_, b), is_a| {
            b[0] = if is_a { 0x5A } else { 0x5B };
        },
        |(a, b)| {
            let _ = black_box(leaky_early_exit_eq(black_box(a), black_box(b)));
        },
    );
    assert!(
        med > T_THRESHOLD,
        "G17.2 positive control failed to detect early-exit timing leak (median |t|={med:.3})"
    );
}

#[test]
#[ignore = "G17.2 release constant-time Welch t-test; run via cargo test --release -p sn-sys --test ct_g17_2 -- --ignored --nocapture --test-threads=1"]
fn g17_2_ct_eq_bytes_constant_time() {
    let samples = samples_per_class();
    let mut state = ([0x5Au8; 4096], [0x5Au8; 4096]);

    let med = median_abs_t(
        "ct_eq_bytes_4096b",
        samples,
        128,
        &mut state,
        |(_, b), is_a| {
            b[0] = if is_a { 0x5A } else { 0x5B };
        },
        |(a, b)| {
            let _ = black_box(ct_eq_bytes(black_box(a), black_box(b)));
        },
    );
    assert!(
        med < T_THRESHOLD,
        "G17.2 ct_eq_bytes exceeded constant-time threshold |t| < {T_THRESHOLD} (median |t|={med:.3})"
    );
}

#[test]
#[ignore = "G17.2 release constant-time Welch t-test; run via cargo test --release -p sn-sys --test ct_g17_2 -- --ignored --nocapture --test-threads=1"]
fn g17_2_mlkem768_implicit_reject_constant_time() {
    let samples = samples_per_class();
    let seed64 = [0x11u8; MLKEM768_SEED_BYTES];
    let seed32 = [0x22u8; MLKEM768_ENCAP_SEED_BYTES];
    let (ek, dk) = mlkem768_keygen_deterministic(&seed64);
    let (ct, _) = match mlkem768_encapsulate_deterministic(&ek, &seed32) {
        Ok(pair) => pair,
        Err(err) => panic!("mlkem768_encapsulate_deterministic failed: {err:?}"),
    };
    let orig_ct0 = ct[0];
    let mut state = (dk, ct, orig_ct0);

    let med = median_abs_t(
        "mlkem768_decapsulate_implicit_reject",
        samples,
        4,
        &mut state,
        |(_, ct_buf, orig0), is_a| {
            ct_buf[0] = if is_a { *orig0 } else { *orig0 ^ 0x01 };
        },
        |(dk_buf, ct_buf, _)| {
            let _ = black_box(mlkem768_decapsulate(black_box(dk_buf), black_box(ct_buf)));
        },
    );
    assert!(
        med < T_THRESHOLD,
        "G17.2 mlkem768_decapsulate exceeded constant-time threshold |t| < {T_THRESHOLD} (median |t|={med:.3})"
    );
}

#[test]
#[ignore = "G17.2 release constant-time Welch t-test; run via cargo test --release -p sn-sys --test ct_g17_2 -- --ignored --nocapture --test-threads=1"]
fn g17_2_x25519_montgomery_ladder_constant_time() {
    let samples = samples_per_class();
    let mut state = ([0x00u8; X25519_KEY_BYTES], X25519_BASEPOINT);

    let med = median_abs_t(
        "x25519_montgomery_ladder",
        samples,
        2,
        &mut state,
        |(scalar, _), is_a| {
            scalar.fill(if is_a { 0x00 } else { 0xFF });
        },
        |(scalar, u_coord)| {
            let _ = black_box(x25519(black_box(scalar), black_box(u_coord)));
        },
    );
    assert!(
        med < T_THRESHOLD,
        "G17.2 x25519 exceeded constant-time threshold |t| < {T_THRESHOLD} (median |t|={med:.3})"
    );
}

#[test]
#[ignore = "G17.2 release constant-time Welch t-test; run via cargo test --release -p sn-sys --test ct_g17_2 -- --ignored --nocapture --test-threads=1"]
fn g17_2_xchacha20_poly1305_tag_reject_constant_time() {
    const PT_LEN: usize = 1024;
    const CT_TAG_LEN: usize = PT_LEN + XCHACHA20_TAG_BYTES;

    let samples = samples_per_class();
    let key = [0x42u8; CHACHA20_KEY_BYTES];
    let nonce = [0x24u8; XCHACHA20_NONCE_BYTES];
    let aad = [0xA5u8; 32];
    let plaintext = [0x3Cu8; PT_LEN];

    let mut sealed = [0u8; CT_TAG_LEN];
    let written = match xchacha20_poly1305_seal(&key, &nonce, &aad, &plaintext, &mut sealed) {
        Ok(n) => n,
        Err(err) => panic!("xchacha20_poly1305_seal failed: {err:?}"),
    };
    assert_eq!(written, CT_TAG_LEN);

    let orig_tag0 = sealed[PT_LEN];
    let orig_tag15 = sealed[CT_TAG_LEN - 1];
    let mut state = (
        key,
        nonce,
        aad,
        sealed,
        orig_tag0,
        orig_tag15,
        [0u8; PT_LEN],
    );

    state.3[PT_LEN] = state.4 ^ 0x01;
    state.3[CT_TAG_LEN - 1] = state.5;
    assert_eq!(
        xchacha20_poly1305_open(&state.0, &state.1, &state.2, &state.3, &mut state.6),
        Err(CryptoError::VerificationFailed)
    );
    state.3[PT_LEN] = state.4;
    state.3[CT_TAG_LEN - 1] = state.5 ^ 0x01;
    assert_eq!(
        xchacha20_poly1305_open(&state.0, &state.1, &state.2, &state.3, &mut state.6),
        Err(CryptoError::VerificationFailed)
    );

    let med = median_abs_t(
        "xchacha20_poly1305_open_tag_reject_1024b",
        samples,
        8,
        &mut state,
        |(_, _, _, ct_buf, tag0, tag15, _), is_a| {
            ct_buf[PT_LEN] = if is_a { *tag0 ^ 0x01 } else { *tag0 };
            ct_buf[CT_TAG_LEN - 1] = if is_a { *tag15 } else { *tag15 ^ 0x01 };
        },
        |(k, n, a, ct_buf, _, _, out)| {
            let _ = black_box(xchacha20_poly1305_open(
                black_box(k),
                black_box(n),
                black_box(a),
                black_box(ct_buf),
                black_box(out),
            ));
        },
    );
    assert!(
        med < T_THRESHOLD,
        "G17.2 xchacha20_poly1305_open tag reject exceeded constant-time threshold |t| < {T_THRESHOLD} (median |t|={med:.3})"
    );
}

#[test]
#[ignore = "G17.2 release constant-time Welch t-test; run via cargo test --release -p sn-sys --test ct_g17_2 -- --ignored --nocapture --test-threads=1"]
fn g17_2_mcu_static_vault_ct_eq_constant_time() {
    struct VaultState {
        vault: McuStaticVault<8>,
        ss0: Secret<SharedSecret>,
        ss1: Option<Secret<SharedSecret>>,
        secret_same: [u8; 32],
        secret_diff0: [u8; 32],
    }

    let samples = samples_per_class();
    let mut vault = McuStaticVault::<8>::new(TargetProfile::McuRp2350, SiliconStepping::Rp2350A4);
    let secret_same = [0x5Au8; 32];
    let mut secret_diff0 = secret_same;
    secret_diff0[0] ^= 0x01;

    let ss0 = match vault.import_shared_secret(&secret_same) {
        Ok(h) => h,
        Err(err) => panic!("import_shared_secret ss0 failed: {err:?}"),
    };
    let mut state = VaultState {
        vault,
        ss0,
        ss1: None,
        secret_same,
        secret_diff0,
    };

    let prepare = |s: &mut VaultState, is_a: bool| {
        if let Some(prev) = s.ss1.take()
            && let Err(err) = s.vault.revoke_shared_secret(prev)
        {
            panic!("revoke_shared_secret prev failed: {err:?}");
        }
        let next = if is_a {
            &s.secret_same
        } else {
            &s.secret_diff0
        };
        let handle = match s.vault.import_shared_secret(next) {
            Ok(h) => h,
            Err(err) => panic!("import_shared_secret ss1 failed: {err:?}"),
        };
        s.ss1 = Some(handle);
    };

    prepare(&mut state, true);
    let ss1_a = match state.ss1.as_ref() {
        Some(h) => h,
        None => panic!("expected live ss1 for class A"),
    };
    assert_eq!(state.vault.ct_eq_shared(&state.ss0, ss1_a), Ok(true));
    prepare(&mut state, false);
    let ss1_b = match state.ss1.as_ref() {
        Some(h) => h,
        None => panic!("expected live ss1 for class B"),
    };
    assert_eq!(state.vault.ct_eq_shared(&state.ss0, ss1_b), Ok(false));

    let med = median_abs_t(
        "mcu_static_vault_ct_eq_shared_32b",
        samples,
        512,
        &mut state,
        prepare,
        |s| {
            if let Some(ss1_ref) = s.ss1.as_ref() {
                let _ = black_box(s.vault.ct_eq_shared(black_box(&s.ss0), black_box(ss1_ref)));
            }
        },
    );
    if let Some(prev) = state.ss1.take()
        && let Err(err) = state.vault.revoke_shared_secret(prev)
    {
        panic!("revoke_shared_secret ss1 failed: {err:?}");
    }
    if let Err(err) = state.vault.revoke_shared_secret(state.ss0) {
        panic!("revoke_shared_secret ss0 failed: {err:?}");
    }
    assert!(
        med < T_THRESHOLD,
        "G17.2 McuStaticVault::ct_eq_shared exceeded constant-time threshold |t| < {T_THRESHOLD} (median |t|={med:.3})"
    );
}

#[test]
#[ignore = "G17.2 release constant-time Welch t-test; run via cargo test --release -p sn-sys --test ct_g17_2 -- --ignored --nocapture --test-threads=1"]
fn g17_2_ed25519_sign_constant_time() {
    let samples = samples_per_class();
    let seed_a = [0x00u8; ED25519_SEED_BYTES];
    let seed_b = [0xFFu8; ED25519_SEED_BYTES];
    let msg = [0x3Cu8; 64];

    let pk_a = ed25519_public_key(&seed_a);
    let pk_b = ed25519_public_key(&seed_b);
    let sig_a = ed25519_sign(&seed_a, &msg);
    let sig_b = ed25519_sign(&seed_b, &msg);
    assert_eq!(ed25519_verify(&pk_a, &msg, &sig_a), Ok(()));
    assert_eq!(ed25519_verify(&pk_b, &msg, &sig_b), Ok(()));

    let mut state = (seed_a, msg);
    let med = median_abs_t(
        "ed25519_sign_64b",
        samples,
        1,
        &mut state,
        |(seed, _), is_a| {
            seed.fill(if is_a { 0x00 } else { 0xFF });
        },
        |(seed, msg_buf)| {
            let _ = black_box(ed25519_sign(black_box(seed), black_box(msg_buf)));
        },
    );
    assert!(
        med < T_THRESHOLD,
        "G17.2 ed25519_sign exceeded constant-time threshold |t| < {T_THRESHOLD} (median |t|={med:.3})"
    );
}

#[test]
#[ignore = "G17.2 release constant-time Welch t-test; run via cargo test --release -p sn-sys --test ct_g17_2 -- --ignored --nocapture --test-threads=1"]
fn g17_2_xwing_decapsulate_implicit_reject_constant_time() {
    let samples = samples_per_class();
    let seed = [0x31u8; XWING_SEED_BYTES];
    let eseed = [0x42u8; XWING_ENCAP_SEED_BYTES];
    let pk = xwing_keygen_deterministic(&seed);
    let (ct, ss_valid) = match xwing_encapsulate_deterministic(&pk, &eseed) {
        Ok(pair) => pair,
        Err(err) => panic!("xwing_encapsulate_deterministic failed: {err:?}"),
    };
    let mut bad_ct = ct;
    bad_ct[0] ^= 0x01;
    let ss_good = xwing_decapsulate(&seed, &ct);
    let ss_bad = xwing_decapsulate(&seed, &bad_ct);
    assert_eq!(ss_good, ss_valid);
    assert_ne!(ss_good, ss_bad);

    let orig_ct0 = ct[0];
    let mut state = (seed, ct, orig_ct0);
    let med = median_abs_t(
        "xwing_decapsulate_implicit_reject",
        samples,
        1,
        &mut state,
        |(_, ct_buf, orig0), is_a| {
            ct_buf[0] = if is_a { *orig0 } else { *orig0 ^ 0x01 };
        },
        |(seed_buf, ct_buf, _)| {
            let _ = black_box(xwing_decapsulate(black_box(seed_buf), black_box(ct_buf)));
        },
    );
    assert!(
        med < T_THRESHOLD,
        "G17.2 xwing_decapsulate exceeded constant-time threshold |t| < {T_THRESHOLD} (median |t|={med:.3})"
    );
}

#[test]
#[ignore = "G17.2 release constant-time Welch t-test; run via cargo test --release -p sn-sys --test ct_g17_2 -- --ignored --nocapture --test-threads=1"]
fn g17_2_x25519_mlkem768_decap_implicit_reject_constant_time() {
    let samples = samples_per_class();
    let mlkem_seed64 = [0x17u8; MLKEM768_SEED_BYTES];
    let client_x_sk = [0x28u8; X25519_KEY_BYTES];
    let server_x_sk = [0x39u8; X25519_KEY_BYTES];
    let encap_seed32 = [0x4Au8; MLKEM768_ENCAP_SEED_BYTES];

    let (client_share, mlkem_dk) =
        x25519_mlkem768_client_keygen_deterministic(&mlkem_seed64, &client_x_sk);
    let (server_share, ss_expected) = match x25519_mlkem768_server_encap_deterministic(
        &client_share,
        &encap_seed32,
        &server_x_sk,
    ) {
        Ok(pair) => pair,
        Err(err) => panic!("x25519_mlkem768_server_encap_deterministic failed: {err:?}"),
    };

    let mut bad_server_share = server_share;
    bad_server_share[0] ^= 0x01;
    let ss_good = match x25519_mlkem768_client_decap(&mlkem_dk, &client_x_sk, &server_share) {
        Ok(ss) => ss,
        Err(err) => panic!("x25519_mlkem768_client_decap valid failed: {err:?}"),
    };
    let ss_bad = match x25519_mlkem768_client_decap(&mlkem_dk, &client_x_sk, &bad_server_share) {
        Ok(ss) => ss,
        Err(err) => panic!("x25519_mlkem768_client_decap tampered failed: {err:?}"),
    };
    assert_eq!(ss_good, ss_expected);
    assert_ne!(ss_good, ss_bad);

    let orig0 = server_share[0];
    let mut state = (mlkem_dk, client_x_sk, server_share, orig0);
    let med = median_abs_t(
        "x25519_mlkem768_decap_implicit_reject",
        samples,
        1,
        &mut state,
        |(_, _, share_buf, orig), is_a| {
            share_buf[0] = if is_a { *orig } else { *orig ^ 0x01 };
        },
        |(dk_buf, x_sk_buf, share_buf, _)| {
            let _ = black_box(x25519_mlkem768_client_decap(
                black_box(dk_buf),
                black_box(x_sk_buf),
                black_box(share_buf),
            ));
        },
    );
    assert!(
        med < T_THRESHOLD,
        "G17.2 x25519_mlkem768_client_decap exceeded constant-time threshold |t| < {T_THRESHOLD} (median |t|={med:.3})"
    );
}

#[test]
#[ignore = "G17.2 release constant-time Welch t-test; run via cargo test --release -p sn-sys --test ct_g17_2 -- --ignored --nocapture --test-threads=1"]
fn g17_2_compsig_verify_non_short_circuit_constant_time() {
    const MLDSA65_C_TILDE_BYTES: usize = 48;
    const Z_TAMPER_OFFSET: usize = COMPSIG_RAND_BYTES + MLDSA65_C_TILDE_BYTES;
    const ED_S_TAMPER_OFFSET: usize = COMPSIG_RAND_BYTES + MLDSA65_SIG_BYTES + 32;

    let samples = samples_per_class();
    let seed64 = [0x51u8; COMPSIG_KEYGEN_SEED_BYTES];
    let rand64 = [0x62u8; COMPSIG_SIGN_RAND_BYTES];
    let ctx = b"shulni.g17.2.ct";
    let msg = [0x55u8; 64];

    let (vk, sk) = compsig_keypair_from_seed64(&seed64);
    let sig = match compsig_sign_deterministic(&sk, &msg, ctx, &rand64) {
        Ok(s) => s,
        Err(err) => panic!("compsig_sign_deterministic failed: {err:?}"),
    };
    assert_eq!(compsig_verify(&vk, &msg, ctx, &sig), Ok(()));

    let mut sig_bad_mldsa = sig;
    sig_bad_mldsa[Z_TAMPER_OFFSET] ^= 0x01;
    assert_eq!(
        compsig_verify(&vk, &msg, ctx, &sig_bad_mldsa),
        Err(CryptoError::VerificationFailed)
    );

    let mut sig_bad_ed = sig;
    sig_bad_ed[ED_S_TAMPER_OFFSET] ^= 0x01;
    assert_eq!(
        compsig_verify(&vk, &msg, ctx, &sig_bad_ed),
        Err(CryptoError::VerificationFailed)
    );

    let orig_z0 = sig[Z_TAMPER_OFFSET];
    let orig_ed_s0 = sig[ED_S_TAMPER_OFFSET];
    let mut state = (vk, msg, ctx, sig, orig_z0, orig_ed_s0);

    let med = median_abs_t(
        "compsig_verify_non_short_circuit",
        samples,
        1,
        &mut state,
        |(_, _, _, sig_buf, z0, ed_s0), is_a| {
            sig_buf[Z_TAMPER_OFFSET] = if is_a { *z0 ^ 0x01 } else { *z0 };
            sig_buf[ED_S_TAMPER_OFFSET] = if is_a { *ed_s0 } else { *ed_s0 ^ 0x01 };
        },
        |(vk_buf, msg_buf, ctx_buf, sig_buf, _, _)| {
            let _ = black_box(compsig_verify(
                black_box(vk_buf),
                black_box(msg_buf),
                black_box(*ctx_buf),
                black_box(sig_buf),
            ));
        },
    );
    assert!(
        med < T_THRESHOLD,
        "G17.2 compsig_verify non-short-circuit check exceeded constant-time threshold |t| < {T_THRESHOLD} (median |t|={med:.3})"
    );
}

#[test]
#[ignore = "G17.2 release constant-time Welch t-test; run via cargo test --release -p sn-sys --test ct_g17_2 -- --ignored --nocapture --test-threads=1"]
fn g17_2_ct_eq_32b_tag_constant_time() {
    let samples = samples_per_class();
    let mut state = ([0x5Au8; 32], [0x5Au8; 32]);

    let med = median_abs_t(
        "ct_eq_bytes_32b_tag",
        samples,
        1024,
        &mut state,
        |(_, b), is_a| {
            b[0] = if is_a { 0x5A } else { 0x5B };
        },
        |(a, b)| {
            let _ = black_box(ct_eq_bytes(black_box(a), black_box(b)));
        },
    );
    assert!(
        med < T_THRESHOLD,
        "G17.2 ct_eq_bytes (32B tag) exceeded constant-time threshold |t| < {T_THRESHOLD} (median |t|={med:.3})"
    );
}

#[test]
#[ignore = "G17.2 release constant-time Welch t-test; run via cargo test --release -p sn-sys --test ct_g17_2 -- --ignored --nocapture --test-threads=1"]
fn g17_2_xwing_combine_constant_time() {
    let samples = samples_per_class();
    let class_a_m = [0x00u8; 32];
    let class_a_x = [0x00u8; 32];
    let class_b_m = [0xA5u8; 32];
    let class_b_x = [0x5Au8; 32];
    let mut state = ([0x00u8; 32], [0x00u8; 32], [0x33u8; 32], [0x44u8; 32]);

    let med = median_abs_t(
        "xwing_combine",
        samples,
        64,
        &mut state,
        |(ss_m, ss_x, _, _), is_a| {
            let (src_m, src_x) = if is_a {
                (&class_a_m, &class_a_x)
            } else {
                (&class_b_m, &class_b_x)
            };
            ss_m.copy_from_slice(src_m);
            ss_x.copy_from_slice(src_x);
        },
        |(ss_m, ss_x, ct_x, pk_x)| {
            let _ = black_box(xwing_combine(
                black_box(ss_m),
                black_box(ss_x),
                black_box(ct_x),
                black_box(pk_x),
            ));
        },
    );
    assert!(
        med < T_THRESHOLD,
        "G17.2 xwing_combine exceeded constant-time threshold |t| < {T_THRESHOLD} (median |t|={med:.3})"
    );
}
