#![forbid(unsafe_code)]

//! `G17.1` PQC round-trip (`10,000` deterministic cases) and live OpenSSL differential oracle.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sn_base::{CryptoError, XCHACHA20_NONCE_BYTES};
use sn_sys::{
    CHACHA20_KEY_BYTES, CHACHA20_NONCE_BYTES, COMPSIG_KEYGEN_SEED_BYTES, COMPSIG_SIG_BYTES,
    COMPSIG_SIGN_RAND_BYTES, DTN_XWING_OVERHEAD_BYTES, ED25519_SEED_BYTES, MLDSA65_RND_BYTES,
    MLDSA65_SEED_BYTES, MLDSA65_VK_BYTES, MLKEM768_CT_BYTES, MLKEM768_EK_BYTES,
    MLKEM768_ENCAP_SEED_BYTES, MLKEM768_SEED_BYTES, MLKEM768_SS_BYTES, SLHDSA_SHAKE_192S_PK_BYTES,
    SLHDSA_SHAKE_192S_SIG_BYTES, X25519_KEY_BYTES, XWING_ENCAP_SEED_BYTES, XWING_SEED_BYTES,
    compsig_keypair_from_seed64, compsig_sign_deterministic, compsig_verify, dtn_xwing_open_into,
    dtn_xwing_seal_into, ed25519_public_key, ed25519_sign, ed25519_verify,
    mldsa65_keygen_deterministic, mldsa65_sign_deterministic, mldsa65_verify, mlkem768_decapsulate,
    mlkem768_encapsulate_deterministic, mlkem768_keygen_deterministic, slhdsa_shake_192s_verify,
    x25519, x25519_basepoint, x25519_checked, x25519_mlkem768_client_decap,
    x25519_mlkem768_client_keygen_deterministic, x25519_mlkem768_server_encap_deterministic,
    xchacha20_poly1305_open, xchacha20_poly1305_seal, xwing_decapsulate,
    xwing_encapsulate_deterministic, xwing_keygen_deterministic,
};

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

    fn fill(&mut self, buf: &mut [u8]) {
        for chunk in buf.chunks_mut(8) {
            let bytes = self.next_u64().to_le_bytes();
            let n = chunk.len();
            chunk.copy_from_slice(&bytes[..n]);
        }
    }
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Result<Self, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("shulni-g17-1-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        Ok(Self { path })
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn openssl_available() -> bool {
    Command::new("openssl")
        .arg("version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn openssl_has_algo(list_flag: &str, needle: &str) -> bool {
    Command::new("openssl")
        .args(["list", list_flag])
        .output()
        .is_ok_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).contains(needle))
}

fn wrap_der(prefix: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(prefix.len() + payload.len());
    out.extend_from_slice(prefix);
    out.extend_from_slice(payload);
    out
}

#[test]
fn g17_1_ten_thousand_pqc_roundtrips_and_tamper_rejection() -> Result<(), String> {
    let mut rng = XorShift64(0x6171_2026_1000_0001);
    let mut total = 0usize;

    // 1. XChaCha20-Poly1305: 4,000 round-trips + 1-bit tamper rejection.
    for i in 0usize..4_000 {
        let mut key = [0u8; CHACHA20_KEY_BYTES];
        let mut nonce = [0u8; XCHACHA20_NONCE_BYTES];
        let mut aad = [0u8; 16];
        let mut pt = [0u8; 64];
        rng.fill(&mut key);
        rng.fill(&mut nonce);
        rng.fill(&mut aad);
        rng.fill(&mut pt);
        let msg_len = (i % pt.len()) + 1;
        let mut ct = [0u8; 80];
        let mut dec = [0u8; 64];
        let ct_len = xchacha20_poly1305_seal(&key, &nonce, &aad, &pt[..msg_len], &mut ct)
            .map_err(|e| format!("xchacha seal {i}: {e:?}"))?;
        let dec_len = xchacha20_poly1305_open(&key, &nonce, &aad, &ct[..ct_len], &mut dec)
            .map_err(|e| format!("xchacha open {i}: {e:?}"))?;
        assert_eq!(&dec[..dec_len], &pt[..msg_len]);
        if i % 4 == 0 {
            let mut bad_ct = ct;
            bad_ct[i % ct_len] ^= 0x01;
            assert!(
                xchacha20_poly1305_open(&key, &nonce, &aad, &bad_ct[..ct_len], &mut dec).is_err()
            );
        } else if i % 4 == 1 {
            let mut bad_aad = aad;
            bad_aad[i % aad.len()] ^= 0x80;
            assert!(
                xchacha20_poly1305_open(&key, &nonce, &bad_aad, &ct[..ct_len], &mut dec).is_err()
            );
        }
        total += 1;
    }

    // 2. X25519: 3,000 DH symmetry round-trips + low-order rejection.
    let zero_pt = [0u8; X25519_KEY_BYTES];
    for i in 0usize..3_000 {
        let mut sk_a = [0u8; X25519_KEY_BYTES];
        let mut sk_b = [0u8; X25519_KEY_BYTES];
        rng.fill(&mut sk_a);
        rng.fill(&mut sk_b);
        let pk_a = x25519_basepoint(&sk_a);
        let pk_b = x25519_basepoint(&sk_b);
        let ss_ab = x25519_checked(&sk_a, &pk_b).map_err(|e| format!("x25519 ab {i}: {e:?}"))?;
        let ss_ba = x25519_checked(&sk_b, &pk_a).map_err(|e| format!("x25519 ba {i}: {e:?}"))?;
        assert_eq!(ss_ab, ss_ba);
        if i == 0 {
            assert_eq!(
                x25519_checked(&sk_a, &zero_pt),
                Err(CryptoError::VerificationFailed)
            );
        }
        total += 1;
    }

    // 3. Ed25519: 2,500 sign/verify round-trips + tamper rejection.
    for i in 0usize..2_500 {
        let mut seed = [0u8; ED25519_SEED_BYTES];
        let mut msg = [0u8; 48];
        rng.fill(&mut seed);
        rng.fill(&mut msg);
        let pk = ed25519_public_key(&seed);
        let sig = ed25519_sign(&seed, &msg);
        ed25519_verify(&pk, &msg, &sig).map_err(|e| format!("ed25519 verify {i}: {e:?}"))?;
        if i % 10 == 0 {
            let mut bad_sig = sig;
            bad_sig[i % bad_sig.len()] ^= 0x01;
            assert!(ed25519_verify(&pk, &msg, &bad_sig).is_err());
        } else if i % 10 == 1 {
            let mut bad_msg = msg;
            bad_msg[i % bad_msg.len()] ^= 0x01;
            assert!(ed25519_verify(&pk, &bad_msg, &sig).is_err());
        }
        total += 1;
    }

    // 4. ML-KEM-768 (FIPS 203): 200 round-trips (20 keypairs x 10 encap/decap).
    for k in 0usize..20 {
        let mut seed = [0u8; MLKEM768_SEED_BYTES];
        rng.fill(&mut seed);
        let (ek, dk) = mlkem768_keygen_deterministic(&seed);
        for j in 0usize..10 {
            let mut m = [0u8; MLKEM768_ENCAP_SEED_BYTES];
            rng.fill(&mut m);
            let (ct, ss_enc) = mlkem768_encapsulate_deterministic(&ek, &m)
                .map_err(|e| format!("mlkem768 encap {k}/{j}: {e:?}"))?;
            let ss_dec = mlkem768_decapsulate(&dk, &ct);
            assert_eq!(ss_enc, ss_dec, "mlkem768 round-trip {k}/{j}");
            if j == 0 {
                let mut bad_ct = ct;
                bad_ct[k % bad_ct.len()] ^= 0x01;
                let ss_bad1 = mlkem768_decapsulate(&dk, &bad_ct);
                let ss_bad2 = mlkem768_decapsulate(&dk, &bad_ct);
                assert_ne!(ss_bad1, ss_enc, "mlkem768 tamper must reject {k}");
                assert_eq!(
                    ss_bad1, ss_bad2,
                    "mlkem768 implicit reject deterministic {k}"
                );
            }
            total += 1;
        }
    }

    // 5. X25519MLKEM768 (RFC 10024): 100 hybrid round-trips (10 keypairs x 10).
    for k in 0usize..10 {
        let mut ml_seed = [0u8; MLKEM768_SEED_BYTES];
        let mut c_sk = [0u8; X25519_KEY_BYTES];
        rng.fill(&mut ml_seed);
        rng.fill(&mut c_sk);
        let (client_share, dk) = x25519_mlkem768_client_keygen_deterministic(&ml_seed, &c_sk);
        for j in 0usize..10 {
            let mut eseed = [0u8; MLKEM768_ENCAP_SEED_BYTES];
            let mut s_sk = [0u8; X25519_KEY_BYTES];
            rng.fill(&mut eseed);
            rng.fill(&mut s_sk);
            let (server_share, ss_srv) =
                x25519_mlkem768_server_encap_deterministic(&client_share, &eseed, &s_sk)
                    .map_err(|e| format!("hybrid encap {k}/{j}: {e:?}"))?;
            let ss_cli = x25519_mlkem768_client_decap(&dk, &c_sk, &server_share)
                .map_err(|e| format!("hybrid decap {k}/{j}: {e:?}"))?;
            assert_eq!(ss_srv, ss_cli);
            if j == 0 {
                let mut bad_share = server_share;
                bad_share[k % MLKEM768_CT_BYTES] ^= 0x01;
                let ss_bad = x25519_mlkem768_client_decap(&dk, &c_sk, &bad_share)
                    .map_err(|e| format!("hybrid bad decap {k}: {e:?}"))?;
                assert_ne!(ss_bad, ss_srv);
            }
            total += 1;
        }
    }

    // 6. X-Wing + DTN envelope: 100 round-trips (10 seeds x 10).
    for k in 0usize..10 {
        let mut seed = [0u8; XWING_SEED_BYTES];
        rng.fill(&mut seed);
        let pk = xwing_keygen_deterministic(&seed);
        for j in 0usize..10 {
            let mut eseed = [0u8; XWING_ENCAP_SEED_BYTES];
            rng.fill(&mut eseed);
            if j < 5 {
                let (ct, ss_enc) = xwing_encapsulate_deterministic(&pk, &eseed)
                    .map_err(|e| format!("xwing encap {k}/{j}: {e:?}"))?;
                let ss_dec = xwing_decapsulate(&seed, &ct);
                assert_eq!(ss_enc, ss_dec);
            } else {
                let mut env_id = [0u8; 16];
                let mut nonce = [0u8; CHACHA20_NONCE_BYTES];
                let mut pt = [0u8; 32];
                rng.fill(&mut env_id);
                rng.fill(&mut nonce);
                rng.fill(&mut pt);
                let aad = b"g17.1-dtn";
                let mut packet = [0u8; 32 + DTN_XWING_OVERHEAD_BYTES];
                let mut opened = [0u8; 32];
                let plen = dtn_xwing_seal_into(&pk, &eseed, &env_id, &nonce, aad, &pt, &mut packet)
                    .map_err(|e| format!("dtn seal {k}/{j}: {e:?}"))?;
                let (got_id, got_len) =
                    dtn_xwing_open_into(&seed, aad, &packet[..plen], &mut opened)
                        .map_err(|e| format!("dtn open {k}/{j}: {e:?}"))?;
                assert_eq!(got_id, env_id);
                assert_eq!(&opened[..got_len], &pt);
                if j == 5 {
                    let mut bad_pkt = packet;
                    bad_pkt[plen - 1] ^= 0x01;
                    assert!(
                        dtn_xwing_open_into(&seed, aad, &bad_pkt[..plen], &mut opened).is_err()
                    );
                }
            }
            total += 1;
        }
    }

    // 7. ML-DSA-65 (FIPS 204): 60 round-trips (12 keypairs x 5).
    for k in 0usize..12 {
        let mut seed = [0u8; MLDSA65_SEED_BYTES];
        rng.fill(&mut seed);
        let (vk, sk) = mldsa65_keygen_deterministic(&seed);
        for j in 0usize..5 {
            let mut rnd = [0u8; MLDSA65_RND_BYTES];
            let mut msg = [0u8; 40];
            rng.fill(&mut rnd);
            rng.fill(&mut msg);
            let ctx = b"g17.1";
            let sig = mldsa65_sign_deterministic(&sk, &msg, ctx, &rnd)
                .map_err(|e| format!("mldsa65 sign {k}/{j}: {e:?}"))?;
            mldsa65_verify(&vk, &msg, ctx, &sig)
                .map_err(|e| format!("mldsa65 verify {k}/{j}: {e:?}"))?;
            if j == 0 {
                let mut bad_msg = msg;
                bad_msg[0] ^= 0x01;
                assert!(mldsa65_verify(&vk, &bad_msg, ctx, &sig).is_err());
            }
            total += 1;
        }
    }

    // 8. CompSig (MLDSA65-Ed25519): 40 round-trips (8 keypairs x 5).
    for k in 0usize..8 {
        let mut seed = [0u8; COMPSIG_KEYGEN_SEED_BYTES];
        rng.fill(&mut seed);
        let (vk, sk) = compsig_keypair_from_seed64(&seed);
        for j in 0usize..5 {
            let mut rand64 = [0u8; COMPSIG_SIGN_RAND_BYTES];
            let mut msg = [0u8; 32];
            rng.fill(&mut rand64);
            rng.fill(&mut msg);
            let ctx = b"g17.1-comp";
            let sig = compsig_sign_deterministic(&sk, &msg, ctx, &rand64)
                .map_err(|e| format!("compsig sign {k}/{j}: {e:?}"))?;
            compsig_verify(&vk, &msg, ctx, &sig)
                .map_err(|e| format!("compsig verify {k}/{j}: {e:?}"))?;
            if j == 0 {
                let mut bad_ed = sig;
                bad_ed[COMPSIG_SIG_BYTES - 1] ^= 0x01;
                assert!(compsig_verify(&vk, &msg, ctx, &bad_ed).is_err());
            }
            total += 1;
        }
    }

    assert_eq!(total, 10_000, "expected exactly 10,000 G17.1 round-trips");
    Ok(())
}

#[test]
fn g17_1_openssl_differential_oracle_cross_check() -> Result<(), String> {
    if !openssl_available() {
        eprintln!("NOTICE: openssl absent; skipping live G17.1 differential oracle.");
        return Ok(());
    }
    let tmp = TempDir::new("ossl")?;
    let mut rng = XorShift64(0x0551_2026_1701_0001);

    // 1. X25519 derive cross-check.
    if openssl_has_algo("-kem-algorithms", "X25519") {
        let mut sk_a = [0u8; X25519_KEY_BYTES];
        let mut sk_b = [0u8; X25519_KEY_BYTES];
        rng.fill(&mut sk_a);
        rng.fill(&mut sk_b);
        let pk_b = x25519_basepoint(&sk_b);
        let want_ss = x25519(&sk_a, &pk_b);

        const X25519_PKCS8: [u8; 16] = [
            0x30, 0x2E, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2B, 0x65, 0x6E, 0x04, 0x22,
            0x04, 0x20,
        ];
        const X25519_SPKI: [u8; 12] = [
            0x30, 0x2A, 0x30, 0x05, 0x06, 0x03, 0x2B, 0x65, 0x6E, 0x03, 0x21, 0x00,
        ];
        let sk_path = tmp.path.join("x25519_sk.der");
        let pk_path = tmp.path.join("x25519_pk.der");
        let ss_path = tmp.path.join("x25519_ss.bin");
        fs::write(&sk_path, wrap_der(&X25519_PKCS8, &sk_a)).map_err(|e| e.to_string())?;
        fs::write(&pk_path, wrap_der(&X25519_SPKI, &pk_b)).map_err(|e| e.to_string())?;
        let out = Command::new("openssl")
            .args([
                "pkeyutl",
                "-derive",
                "-inkey",
                &sk_path.to_string_lossy(),
                "-keyform",
                "DER",
                "-peerkey",
                &pk_path.to_string_lossy(),
                "-peerform",
                "DER",
                "-out",
                &ss_path.to_string_lossy(),
            ])
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            out.status.success(),
            "openssl X25519 derive failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let got_ss = fs::read(&ss_path).map_err(|e| e.to_string())?;
        assert_eq!(
            got_ss.as_slice(),
            &want_ss,
            "X25519 OpenSSL oracle mismatch"
        );
    }

    // 2. Ed25519 sign/verify cross-check (both directions).
    if openssl_has_algo("-signature-algorithms", "ED25519") {
        let mut seed = [0u8; ED25519_SEED_BYTES];
        rng.fill(&mut seed);
        let pk = ed25519_public_key(&seed);
        let msg = b"shulni-g17-1-ed25519-openssl-oracle";
        let sig = ed25519_sign(&seed, msg);

        const ED_PKCS8: [u8; 16] = [
            0x30, 0x2E, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2B, 0x65, 0x70, 0x04, 0x22,
            0x04, 0x20,
        ];
        const ED_SPKI: [u8; 12] = [
            0x30, 0x2A, 0x30, 0x05, 0x06, 0x03, 0x2B, 0x65, 0x70, 0x03, 0x21, 0x00,
        ];
        let sk_path = tmp.path.join("ed_sk.der");
        let pk_path = tmp.path.join("ed_pk.der");
        let msg_path = tmp.path.join("ed_msg.bin");
        let sig_sn_path = tmp.path.join("ed_sig_sn.bin");
        let sig_ossl_path = tmp.path.join("ed_sig_ossl.bin");
        fs::write(&sk_path, wrap_der(&ED_PKCS8, &seed)).map_err(|e| e.to_string())?;
        fs::write(&pk_path, wrap_der(&ED_SPKI, &pk)).map_err(|e| e.to_string())?;
        fs::write(&msg_path, msg).map_err(|e| e.to_string())?;
        fs::write(&sig_sn_path, sig).map_err(|e| e.to_string())?;

        let ver = Command::new("openssl")
            .args([
                "pkeyutl",
                "-verify",
                "-rawin",
                "-pubin",
                "-inkey",
                &pk_path.to_string_lossy(),
                "-keyform",
                "DER",
                "-in",
                &msg_path.to_string_lossy(),
                "-sigfile",
                &sig_sn_path.to_string_lossy(),
            ])
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            ver.status.success(),
            "openssl failed verifying sn-sys Ed25519 sig: {}",
            String::from_utf8_lossy(&ver.stderr)
        );

        let sign = Command::new("openssl")
            .args([
                "pkeyutl",
                "-sign",
                "-rawin",
                "-inkey",
                &sk_path.to_string_lossy(),
                "-keyform",
                "DER",
                "-in",
                &msg_path.to_string_lossy(),
                "-out",
                &sig_ossl_path.to_string_lossy(),
            ])
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            sign.status.success(),
            "openssl Ed25519 sign failed: {}",
            String::from_utf8_lossy(&sign.stderr)
        );
        let ossl_sig = fs::read(&sig_ossl_path).map_err(|e| e.to_string())?;
        let ossl_arr: [u8; 64] = ossl_sig
            .try_into()
            .map_err(|_| "unexpected Ed25519 sig length".to_owned())?;
        ed25519_verify(&pk, msg, &ossl_arr)
            .map_err(|e| format!("sn-sys failed verifying OpenSSL Ed25519 sig: {e:?}"))?;
    }

    // 3. ML-KEM-768 (FIPS 203) encap/decap cross-check (both directions).
    if openssl_has_algo("-kem-algorithms", "ML-KEM-768") {
        let mut seed = [0u8; MLKEM768_SEED_BYTES];
        let mut eseed = [0u8; MLKEM768_ENCAP_SEED_BYTES];
        rng.fill(&mut seed);
        rng.fill(&mut eseed);
        let (ek, dk) = mlkem768_keygen_deterministic(&seed);

        const MLKEM768_SPKI: [u8; 22] = [
            0x30, 0x82, 0x04, 0xB2, 0x30, 0x0B, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03,
            0x04, 0x04, 0x02, 0x03, 0x82, 0x04, 0xA1, 0x00,
        ];
        const MLKEM768_PKCS8_SEED: [u8; 22] = [
            0x30, 0x54, 0x02, 0x01, 0x00, 0x30, 0x0B, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65,
            0x03, 0x04, 0x04, 0x02, 0x04, 0x42, 0x80, 0x40,
        ];
        let ek_path = tmp.path.join("mlkem768_ek.der");
        let dk_path = tmp.path.join("mlkem768_dk.der");
        let ct_ossl_path = tmp.path.join("mlkem768_ct_ossl.bin");
        let ss_ossl_path = tmp.path.join("mlkem768_ss_ossl.bin");
        fs::write(&ek_path, wrap_der(&MLKEM768_SPKI, &ek)).map_err(|e| e.to_string())?;
        fs::write(&dk_path, wrap_der(&MLKEM768_PKCS8_SEED, &seed)).map_err(|e| e.to_string())?;

        let enc = Command::new("openssl")
            .args([
                "pkeyutl",
                "-encap",
                "-pubin",
                "-inkey",
                &ek_path.to_string_lossy(),
                "-keyform",
                "DER",
                "-out",
                &ct_ossl_path.to_string_lossy(),
                "-secret",
                &ss_ossl_path.to_string_lossy(),
            ])
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            enc.status.success(),
            "openssl ML-KEM-768 encap failed: {}",
            String::from_utf8_lossy(&enc.stderr)
        );
        let ct_ossl = fs::read(&ct_ossl_path).map_err(|e| e.to_string())?;
        let ct_arr: [u8; MLKEM768_CT_BYTES] = ct_ossl
            .try_into()
            .map_err(|_| "unexpected ML-KEM-768 ct length".to_owned())?;
        let ss_ossl = fs::read(&ss_ossl_path).map_err(|e| e.to_string())?;
        let ss_sn = mlkem768_decapsulate(&dk, &ct_arr);
        assert_eq!(
            ss_sn.as_slice(),
            ss_ossl.as_slice(),
            "ML-KEM-768 OpenSSL encap -> sn-sys decap mismatch"
        );

        let (ct_sn, ss_sn_enc) = mlkem768_encapsulate_deterministic(&ek, &eseed)
            .map_err(|e| format!("sn-sys mlkem768 encap: {e:?}"))?;
        let ct_sn_path = tmp.path.join("mlkem768_ct_sn.bin");
        let ss_decap_path = tmp.path.join("mlkem768_ss_decap.bin");
        fs::write(&ct_sn_path, ct_sn).map_err(|e| e.to_string())?;
        let dec = Command::new("openssl")
            .args([
                "pkeyutl",
                "-decap",
                "-inkey",
                &dk_path.to_string_lossy(),
                "-keyform",
                "DER",
                "-in",
                &ct_sn_path.to_string_lossy(),
                "-secret",
                &ss_decap_path.to_string_lossy(),
            ])
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            dec.status.success(),
            "openssl ML-KEM-768 decap failed: {}",
            String::from_utf8_lossy(&dec.stderr)
        );
        let ss_ossl_dec: [u8; MLKEM768_SS_BYTES] = fs::read(&ss_decap_path)
            .map_err(|e| e.to_string())?
            .try_into()
            .map_err(|_| "unexpected ML-KEM-768 ss length".to_owned())?;
        assert_eq!(
            ss_sn_enc, ss_ossl_dec,
            "ML-KEM-768 sn-sys encap -> OpenSSL decap mismatch"
        );
    }

    // 4. ML-DSA-65 (FIPS 204) sign/verify cross-check (both directions).
    if openssl_has_algo("-signature-algorithms", "ML-DSA-65") {
        let mut seed = [0u8; MLDSA65_SEED_BYTES];
        let mut rnd = [0u8; MLDSA65_RND_BYTES];
        rng.fill(&mut seed);
        rng.fill(&mut rnd);
        let (vk, sk) = mldsa65_keygen_deterministic(&seed);
        let msg = b"shulni-g17-1-mldsa65-openssl-oracle";
        let sig = mldsa65_sign_deterministic(&sk, msg, &[], &rnd)
            .map_err(|e| format!("sn-sys mldsa65 sign: {e:?}"))?;

        const MLDSA65_SPKI: [u8; 22] = [
            0x30, 0x82, 0x07, 0xB2, 0x30, 0x0B, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03,
            0x04, 0x03, 0x12, 0x03, 0x82, 0x07, 0xA1, 0x00,
        ];
        let vk_path = tmp.path.join("mldsa65_vk.der");
        let msg_path = tmp.path.join("mldsa65_msg.bin");
        let sig_path = tmp.path.join("mldsa65_sig.bin");
        fs::write(&vk_path, wrap_der(&MLDSA65_SPKI, &vk)).map_err(|e| e.to_string())?;
        fs::write(&msg_path, msg).map_err(|e| e.to_string())?;
        fs::write(&sig_path, sig).map_err(|e| e.to_string())?;

        let ver = Command::new("openssl")
            .args([
                "pkeyutl",
                "-verify",
                "-rawin",
                "-pubin",
                "-inkey",
                &vk_path.to_string_lossy(),
                "-keyform",
                "DER",
                "-in",
                &msg_path.to_string_lossy(),
                "-sigfile",
                &sig_path.to_string_lossy(),
            ])
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            ver.status.success(),
            "openssl failed verifying sn-sys ML-DSA-65 sig: {}",
            String::from_utf8_lossy(&ver.stderr)
        );

        // Reverse direction: OpenSSL generates & signs -> sn-sys verifies.
        let ossl_sk_path = tmp.path.join("ossl_mldsa65_sk.pem");
        let ossl_vk_der = tmp.path.join("ossl_mldsa65_vk.der");
        let ossl_sig_path = tmp.path.join("ossl_mldsa65_sig.bin");
        let keygen = Command::new("openssl")
            .args([
                "genpkey",
                "-algorithm",
                "ML-DSA-65",
                "-out",
                &ossl_sk_path.to_string_lossy(),
            ])
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            keygen.status.success(),
            "openssl ML-DSA-65 keygen failed: {}",
            String::from_utf8_lossy(&keygen.stderr)
        );
        let exp_pub = Command::new("openssl")
            .args([
                "pkey",
                "-in",
                &ossl_sk_path.to_string_lossy(),
                "-pubout",
                "-outform",
                "DER",
                "-out",
                &ossl_vk_der.to_string_lossy(),
            ])
            .output()
            .map_err(|e| e.to_string())?;
        assert!(exp_pub.status.success(), "openssl ML-DSA-65 pubout failed");
        let ossl_sign = Command::new("openssl")
            .args([
                "pkeyutl",
                "-sign",
                "-rawin",
                "-inkey",
                &ossl_sk_path.to_string_lossy(),
                "-in",
                &msg_path.to_string_lossy(),
                "-out",
                &ossl_sig_path.to_string_lossy(),
            ])
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            ossl_sign.status.success(),
            "openssl ML-DSA-65 sign failed: {}",
            String::from_utf8_lossy(&ossl_sign.stderr)
        );
        let vk_bytes = fs::read(&ossl_vk_der).map_err(|e| e.to_string())?;
        assert_eq!(vk_bytes.len(), MLDSA65_SPKI.len() + MLDSA65_VK_BYTES);
        let raw_vk: [u8; MLDSA65_VK_BYTES] = vk_bytes[MLDSA65_SPKI.len()..]
            .try_into()
            .map_err(|_| "unexpected ML-DSA-65 vk length".to_owned())?;
        let raw_sig_vec = fs::read(&ossl_sig_path).map_err(|e| e.to_string())?;
        let raw_sig = raw_sig_vec
            .as_slice()
            .try_into()
            .map_err(|_| "unexpected ML-DSA-65 sig length".to_owned())?;
        mldsa65_verify(&raw_vk, msg, &[], raw_sig)
            .map_err(|e| format!("sn-sys failed verifying OpenSSL ML-DSA-65 sig: {e:?}"))?;
    }

    // 5. SLH-DSA-SHAKE-192s (FIPS 205, OID 2.16.840.1.101.3.4.3.28) OpenSSL -> sn-sys verify.
    if openssl_has_algo("-signature-algorithms", "SLH-DSA-SHAKE-192s") {
        let sk_path = tmp.path.join("ossl_slhdsa_sk.pem");
        let pk_der_path = tmp.path.join("ossl_slhdsa_pk.der");
        let msg_path = tmp.path.join("ossl_slhdsa_msg.bin");
        let sig_path = tmp.path.join("ossl_slhdsa_sig.bin");
        let msg = b"shulni-g17-1-slhdsa-shake-192s-oracle";
        let ctx = b"srx.g17.1";
        fs::write(&msg_path, msg).map_err(|e| e.to_string())?;

        let keygen = Command::new("openssl")
            .args([
                "genpkey",
                "-algorithm",
                "SLH-DSA-SHAKE-192s",
                "-out",
                &sk_path.to_string_lossy(),
            ])
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            keygen.status.success(),
            "openssl SLH-DSA-SHAKE-192s keygen failed: {}",
            String::from_utf8_lossy(&keygen.stderr)
        );
        let pubout = Command::new("openssl")
            .args([
                "pkey",
                "-in",
                &sk_path.to_string_lossy(),
                "-pubout",
                "-outform",
                "DER",
                "-out",
                &pk_der_path.to_string_lossy(),
            ])
            .output()
            .map_err(|e| e.to_string())?;
        assert!(pubout.status.success(), "openssl SLH-DSA pubout failed");
        let spki = fs::read(&pk_der_path).map_err(|e| e.to_string())?;
        const SLHDSA_SPKI_PREFIX: [u8; 18] = [
            0x30, 0x40, 0x30, 0x0B, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x03,
            0x1C, 0x03, 0x31, 0x00,
        ];
        assert_eq!(
            spki.len(),
            SLHDSA_SPKI_PREFIX.len() + SLHDSA_SHAKE_192S_PK_BYTES,
            "unexpected SLH-DSA-SHAKE-192s SPKI length"
        );
        assert_eq!(
            &spki[..SLHDSA_SPKI_PREFIX.len()],
            &SLHDSA_SPKI_PREFIX,
            "SLH-DSA-SHAKE-192s SPKI OID mismatch"
        );
        let raw_pk: [u8; SLHDSA_SHAKE_192S_PK_BYTES] = spki[SLHDSA_SPKI_PREFIX.len()..]
            .try_into()
            .map_err(|_| "unexpected SLH-DSA pk length".to_owned())?;

        let sign = Command::new("openssl")
            .args([
                "pkeyutl",
                "-sign",
                "-rawin",
                "-inkey",
                &sk_path.to_string_lossy(),
                "-pkeyopt",
                "context-string:srx.g17.1",
                "-in",
                &msg_path.to_string_lossy(),
                "-out",
                &sig_path.to_string_lossy(),
            ])
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            sign.status.success(),
            "openssl SLH-DSA-SHAKE-192s sign failed: {}",
            String::from_utf8_lossy(&sign.stderr)
        );
        let sig_vec = fs::read(&sig_path).map_err(|e| e.to_string())?;
        let raw_sig: [u8; SLHDSA_SHAKE_192S_SIG_BYTES] = sig_vec
            .try_into()
            .map_err(|_| "unexpected SLH-DSA sig length".to_owned())?;

        slhdsa_shake_192s_verify(&raw_pk, msg, ctx, &raw_sig)
            .map_err(|e| format!("sn-sys failed verifying OpenSSL SLH-DSA sig: {e:?}"))?;

        let mut bad_msg = *msg;
        bad_msg[0] ^= 0x01;
        assert_eq!(
            slhdsa_shake_192s_verify(&raw_pk, &bad_msg, ctx, &raw_sig),
            Err(CryptoError::VerificationFailed)
        );
        assert_eq!(
            slhdsa_shake_192s_verify(&raw_pk, msg, b"wrong.ctx", &raw_sig),
            Err(CryptoError::VerificationFailed)
        );
        let mut bad_sig = raw_sig;
        bad_sig[bad_sig.len() - 1] ^= 0x01;
        assert_eq!(
            slhdsa_shake_192s_verify(&raw_pk, msg, ctx, &bad_sig),
            Err(CryptoError::VerificationFailed)
        );
    }

    let _ = MLKEM768_EK_BYTES;
    Ok(())
}
