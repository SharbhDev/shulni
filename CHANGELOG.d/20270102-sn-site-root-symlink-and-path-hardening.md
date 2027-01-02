### Fixed

- Verify macOS `/tmp`, `/var`, and `/etc` symlink targets via `read_link` before treating them as system-root exceptions in `sn-site`.
- Reject mixed `/` and `\` separators in `sn-site::cli::validate_cli_path`, scrub unknown `SiteTarget::parse` tokens (`K-INV-12`), and retry `AlreadyExists` temp-file allocation in `write_regular_atomic`.
