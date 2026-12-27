### Security

* Harden `sn-xtask` `g2` HTTP/1.1 endpoint validation, response caps, status/chunk/Content-Length framing, TOML path escaping, and JSON UTF-16 surrogate decoding.
* Harden `sn-xtask` `lib`, `g2`, and `bench` Unix inode checks, atomic writes, `0o700` temp directories, and strict CLI flag bounds.
