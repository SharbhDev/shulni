### Fixed

- Tightened `GRAPH_STORE_CODEC_C_SRC` validation to reject leading-zero shard integers, invalid effect names, mixed path separators in relative source paths, and whitespace-only or control/BiDi characters in relative source paths and node names.
- Added `#include <errno.h>`, 64-attempt `EEXIST` temp-file collision retries, and Windows pre-remove symlink guards to `s0_gs_write_atomic_0600`, and replaced all remaining `snprintf(` calls in `GRAPH_STORE_C_SRC` with dynamic `S0GsByteBuf` builders.
