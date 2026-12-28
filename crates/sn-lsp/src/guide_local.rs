//! Local `guide` effect and forbidden-keyword constants decoupled from `srx-sn` (`ADR-0009`).

/// Wave 0 effects declared by Shulni's `Effect` enum.
pub const REQUIRED_EFFECTS: [&str; 8] = [
    "Alloc", "BlockFfi", "Entropy", "Io", "PqcKem", "PqcSign", "Task", "Timer",
];

/// Keywords prohibited in Shulni (`.sn`) source and grammars.
pub const FORBIDDEN_KEYWORDS: [&str; 8] = [
    "async", "await", "unsafe", "macro", "dyn", "yield", "goto", "setjmp",
];
