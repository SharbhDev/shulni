### Fixed

- Split adjacent `if` statements onto separate lines in `s0_mcp_tool_search` so GCC `-Werror=misleading-indentation` passes under ISO C11 and C23.
- Batch full-corpus markdown paths in `g3_lint_shadow` tests under 16 KiB per invocation so Windows stays within `CreateProcessW` command-line limits.
