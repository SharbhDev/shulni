use std::ffi::OsString;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os()
        .skip(1)
        .take(sn_asset_gen::MAX_CLI_ARGS + 1)
        .collect();
    ExitCode::from(sn_asset_gen::run_cli(&args))
}
