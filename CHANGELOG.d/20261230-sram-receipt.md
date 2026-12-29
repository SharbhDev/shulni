### Added

* `cargo xtask bench sram --receipt <path>` emits the `RP2350` probe with `--profile rp2350`, cross compiles each unit with `-fstack-usage -fcallgraph-info=su`, and links a freestanding ELF with `--no-undefined`.
* The receipt records link map totals, per-function `.su` frames, and the worst-case stack along the call graph for each core. It fails on a recursive cycle, an unbounded dynamic frame, an indirect call, or a heap symbol.
* Commit the first receipt at `bench/rp2350/SRAM_RECEIPT.md`: `36,972 / 262,144 B` with `arm-none-eabi-gcc 16.2.0`.
