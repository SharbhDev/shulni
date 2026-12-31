### Fixed

* `srx-sn` frontend lexer tracks line numbers across escaped newlines in string literals, emits single char-boundary `LEX_BAD_CHAR` spans for non-ASCII characters, and escapes control and invisible BiDi characters in `LEX_BAD_CHAR` diagnostics.
