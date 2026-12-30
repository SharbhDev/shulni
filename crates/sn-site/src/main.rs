use sn_site::cli::{
    Command, MAX_CLI_ARG_BYTES, MAX_CLI_ARGS, parse_args, sanitize_terminal_text, usage_text,
};
use sn_site::error::SiteError;
use sn_site::{build_site, check_site, deploy_site};
use std::env;
use std::process::ExitCode;

fn run() -> Result<(), SiteError> {
    let mut args: Vec<String> = Vec::new();
    for raw in env::args_os().skip(1) {
        if args.len() >= MAX_CLI_ARGS {
            return Err(SiteError::CliUsage(format!(
                "Too many CLI arguments (max {MAX_CLI_ARGS})."
            )));
        }
        if raw.len() > MAX_CLI_ARG_BYTES {
            return Err(SiteError::CliUsage(format!(
                "CLI argument exceeds maximum length of {MAX_CLI_ARG_BYTES} bytes."
            )));
        }
        let s = raw
            .into_string()
            .map_err(|_| SiteError::CliUsage("CLI arguments must be valid UTF-8.".to_owned()))?;
        args.push(s);
    }
    match parse_args(&args)? {
        Command::Help => {
            println!("{}", usage_text());
        }
        Command::Version => {
            println!("sn-site {}", env!("CARGO_PKG_VERSION"));
        }
        Command::Build(opts) => {
            let manifest = build_site(&opts)?;
            print!("{}", manifest.to_json_string());
        }
        Command::Check(opts) => {
            let report = check_site(&opts)?;
            for m in &report.manifests {
                println!(
                    "OK target={} routes={} js={} wasm={} broken_links={} max_gz={}B total={}B",
                    m.target,
                    m.route_count,
                    m.js_file_count,
                    m.wasm_file_count,
                    m.broken_link_count,
                    m.max_page_gzip_bytes,
                    m.total_bytes
                );
            }
        }
        Command::Deploy(opts) => {
            let r = deploy_site(&opts)?;
            println!(
                "OK deploy project={} branch={} dry_run={} files={} unique_assets={} uploaded={} batches={} headers={} redirects={} id={} url={}",
                r.project,
                r.branch,
                r.dry_run,
                r.total_files,
                r.unique_assets,
                r.uploaded_assets,
                r.batch_count,
                r.has_headers,
                r.has_redirects,
                r.deployment_id.as_deref().unwrap_or("-"),
                r.deployment_url.as_deref().unwrap_or("-")
            );
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("ERROR: {}", sanitize_terminal_text(&err.to_string()));
            ExitCode::FAILURE
        }
    }
}
