### Fixed

* `srx-sn` and `sn-xtask` (`cc_driver`): validate include, source, and output paths, scrub secrets in `SRX_SN_C_STD` errors, reject MSVC sanitizer flags, block `@` response-file and positional `-` source injection, close trailing `-x c++` state with `-x none`, avoid duplicate `/Fo:` separators, and skip `cl.exe` during Windows `C23` compiler detection.
