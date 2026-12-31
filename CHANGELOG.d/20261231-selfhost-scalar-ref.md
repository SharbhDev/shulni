### Fixed

* The self-hosted emitter dereferences a scalar `&T` or `&mut T` parameter. It emitted invalid C for a read, an assignment, or a compound assignment (#401).
