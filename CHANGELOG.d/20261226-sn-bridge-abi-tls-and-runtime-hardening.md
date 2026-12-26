### Security

- Reject invalid identifiers, duplicate declarations, unknown effects, and code-injection characters in `sn-bridge` seam validation.
- Harden `sn-bridge` TLS `ClientHello` parsing, control/OSC canary scrubbing, symlink directory checks, runtime batch validation, and CLI parsing.
