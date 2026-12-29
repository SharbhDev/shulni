//! `G15` llguidance per-token mask latency benchmark for the `srx-sn grammar-ebnf` Lark grammar.
//!
//! For each corpus `.sn` file the benchmark replays the file token by token through an
//! llguidance `Matcher` and times every `compute_mask()` call: the work an inference engine
//! performs once per decoded token. It prints one JSON summary line on `stdout`.
//!
//! Usage:
//!   sn-bench-llg --grammar <grammar.lark> [--tokenizer <tokenizer.json>]
//!                [--warmup <n>] <file.sn>...
//!
//! Without `--tokenizer`, the benchmark uses llguidance's synthetic single-byte tokenizer.

use std::fs;
use std::process::ExitCode;
use std::time::Instant;

use llguidance::api::TopLevelGrammar;
use llguidance::toktrie::{ApproximateTokEnv, TokEnv};
use llguidance::{Matcher, ParserFactory};

struct Args {
    grammar: String,
    tokenizer: Option<String>,
    warmup: usize,
    files: Vec<String>,
}

fn parse_args() -> Result<Args, String> {
    let mut grammar = None;
    let mut tokenizer = None;
    let mut warmup = 1usize;
    let mut files = Vec::new();
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--grammar" => grammar = it.next(),
            "--tokenizer" => tokenizer = it.next(),
            "--warmup" => {
                warmup = it
                    .next()
                    .ok_or("--warmup needs a value")?
                    .parse()
                    .map_err(|e| format!("--warmup: {e}"))?;
            }
            other if other.starts_with('-') => return Err(format!("unknown flag '{other}'")),
            path => files.push(path.to_owned()),
        }
    }
    let grammar = grammar.ok_or("missing --grammar <grammar.lark>")?;
    if files.is_empty() {
        return Err("no corpus files given".to_owned());
    }
    Ok(Args {
        grammar,
        tokenizer,
        warmup,
        files,
    })
}

fn tok_env(path: Option<&str>) -> Result<(TokEnv, String), String> {
    match path {
        None => Ok((
            ApproximateTokEnv::single_byte_env(),
            "synthetic-single-byte".to_owned(),
        )),
        Some(p) => {
            let tok = toktrie_hf_tokenizers::ByteTokenizer::from_file(p)
                .map_err(|e| format!("tokenizer '{p}': {e}"))?;
            // Report the file name only so receipts never carry absolute local paths.
            let label = std::path::Path::new(p).file_name().map_or_else(
                || "tokenizer.json".to_owned(),
                |n| n.to_string_lossy().into_owned(),
            );
            Ok((tok.into_tok_env(None).map_err(|e| e.to_string())?, label))
        }
    }
}

/// Outcome of replaying one corpus file.
struct Replay {
    accepted: bool,
    tokens: usize,
    note: String,
}

fn replay(
    factory: &ParserFactory,
    env: &TokEnv,
    lark: &str,
    text: &str,
    samples: Option<&mut Vec<u64>>,
) -> Replay {
    let grammar = TopLevelGrammar::from_lark(lark.to_owned());
    let parser = factory.create_parser(grammar);
    let mut matcher = Matcher::new(parser);
    let tokens = env.tokenize(text);
    let mut local: Vec<u64> = Vec::with_capacity(tokens.len());
    for (i, &tok) in tokens.iter().enumerate() {
        let t0 = Instant::now();
        let mask = match matcher.compute_mask() {
            Ok(m) => m,
            Err(e) => {
                return Replay {
                    accepted: false,
                    tokens: i,
                    note: format!("mask error at token {i}: {e}"),
                };
            }
        };
        local.push(u64::try_from(t0.elapsed().as_nanos()).unwrap_or(u64::MAX));
        if !mask.is_allowed(tok) {
            return Replay {
                accepted: false,
                tokens: i,
                note: format!("grammar rejects token {i}"),
            };
        }
        if let Err(e) = matcher.consume_token(tok) {
            return Replay {
                accepted: false,
                tokens: i,
                note: format!("consume error at token {i}: {e}"),
            };
        }
    }
    if let Some(s) = samples {
        s.extend_from_slice(&local);
    }
    Replay {
        accepted: true,
        tokens: tokens.len(),
        note: String::new(),
    }
}

fn percentile(sorted: &[u64], p: usize) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    // Nearest-rank percentile.
    let rank = (p * sorted.len()).div_ceil(100).max(1);
    sorted[rank - 1]
}

fn ms(ns: u64) -> String {
    format!("{:.3}", ns as f64 / 1_000_000.0)
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    let lark = fs::read_to_string(&args.grammar)
        .map_err(|e| format!("grammar '{}': {e}", args.grammar))?;
    let (env, tokenizer_label) = tok_env(args.tokenizer.as_deref())?;
    let mut factory = ParserFactory::new_simple(&env).map_err(|e| e.to_string())?;
    factory.set_stderr_log_level(0);

    let mut corpus = Vec::with_capacity(args.files.len());
    for f in &args.files {
        let text = fs::read_to_string(f).map_err(|e| format!("corpus '{f}': {e}"))?;
        corpus.push((f.clone(), text));
    }
    for _ in 0..args.warmup {
        for (_, text) in &corpus {
            let _ = replay(&factory, &env, &lark, text, None);
        }
    }

    let mut samples: Vec<u64> = Vec::new();
    let mut accepted = 0usize;
    let mut rejected = Vec::new();
    for (name, text) in &corpus {
        let r = replay(&factory, &env, &lark, text, Some(&mut samples));
        if r.accepted {
            accepted += 1;
        } else {
            rejected.push(format!(
                "{{\"file\":\"{}\",\"tokens_ok\":{},\"note\":\"{}\"}}",
                json_escape(name),
                r.tokens,
                json_escape(&r.note)
            ));
        }
    }
    samples.sort_unstable();
    let mean = if samples.is_empty() {
        0
    } else {
        samples.iter().sum::<u64>() / samples.len() as u64
    };
    println!(
        "{{\"schema_version\":1,\"tokenizer\":\"{}\",\"vocab_size\":{},\"files\":{},\"files_accepted\":{},\"mask_samples\":{},\"p50_ms\":{},\"p95_ms\":{},\"p99_ms\":{},\"max_ms\":{},\"mean_ms\":{},\"rejected\":[{}]}}",
        json_escape(&tokenizer_label),
        env.tok_trie().vocab_size(),
        corpus.len(),
        accepted,
        samples.len(),
        ms(percentile(&samples, 50)),
        ms(percentile(&samples, 95)),
        ms(percentile(&samples, 99)),
        ms(samples.last().copied().unwrap_or(0)),
        ms(mean),
        rejected.join(",")
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("sn-bench-llg: {e}");
            ExitCode::from(3)
        }
    }
}
