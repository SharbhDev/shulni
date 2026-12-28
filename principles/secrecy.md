# SN-P02: Compile-Time Secret Opacity and Crypto Isolation

* **Author:** Sarvex ☠ Jatasra (`sarvex.jatasra@gmail.com`)
* **Version:** `0.0.1`
* **Status:** Normative
* **Standard:** ASD-STE100 Issue 9
* **Precedence:** Rank 1 — Hard Boundary
* **Sharbh Mapping:** `P-02`
* **References:** [Principles Index](./README.md) | [Compiler Spec](../specs/sn.md) | [ADR-0001](../adr/0001-stage1-c11.md)

## 1. Normative Rule

Cryptographic secrets remain opaque affine handles (`Secret<T>`, `SN-INV-01`) inside normal `.sn` code. `Backend Tier 1` ISO C11 never compiles constant-time cryptographic kernels, `zeroize`, or `subtle` routines.

## 2. Mechanism and Current Bindings

* `crates/sn-sys/src/crypto.rs` defines affine `Secret<T>` handles (`(index, generation)`) and the 9-verb `PqcEngine` trait without caller-supplied nonces.
* `srx-sn` rejects `Clone`, `Debug`, `Display`, `Serialize`, indexing, slicing, equality (`Eq -> Bool`), and plaintext `FrameLayout` storage on `Secret<T>`.
* Cryptographic implementations link externally as `-fno-lto` static `.a` archives (`HostOsSlab` on hosts, `McuStaticVault` on `RP2350`).

## 3. Enforcement Gates

| Gate | Status | Check |
| :--- | :--- | :--- |
| `SN-INV-01` negative compile checks (`G17.6`) | Live | `crates/srx-sn/tests/conformance.rs` |
| `@crypto_leaf` rejection in `Backend Tier 1` C11 (`G17.3`) | Live | `crypto_leaf_rejected_by_stage1_c11` |
| NIST ACVP KATs & `ctgrind`/`dudect` (`G17.1`, `G17.2`) | Planned | External Track A `srx-pqc-sys` archive |

## 4. Refused Anti-Patterns

* Passing caller-supplied nonces to AEAD `seal` or `open`.
* Compiling lattice cryptography through optimizing ISO C11 or Cargo thin-LTO profiles.
* Allowing unarmored `Secret<T>` bytes inside diagnostics or `.srxcap` bundles.

## 5. Trade-Offs and Precedence

* External `-fno-lto` archives add build orchestration steps, yet prevent compiler dead-store elimination of `zeroize` and timing leaks.
* `SN-P02` vetoes performance optimizations that inspect or copy secret material.

## 6. Evidence Base

* **Supporting:** [`10.1109/PROC.1975.9939`](https://doi.org/10.1109/PROC.1975.9939) (Saltzer and Schroeder complete mediation and least privilege).
* **Counter-Evidence:** [`10.1145/362375.362389`](https://doi.org/10.1145/362375.362389) (Lampson shows covert timing channels defeat naive isolation; Shulni requires constant-time external archives and `G17.2`).

## 7. Cross-References

* [SN-P03 Authority](./authority.md) | [SN-P05 Soundness](./soundness.md) | [Gates Ledger](../.srx/gates.yaml)
