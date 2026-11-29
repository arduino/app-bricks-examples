// SPDX-FileCopyrightText: Copyright (C) Arduino s.r.l. and/or its affiliated companies
//
// SPDX-License-Identifier: MPL-2.0

//! sysmon-collector: reads /proc and /sys and prints JSON for the App Lab app.
//!
//! Default mode streams one JSON object per line on stdout:
//!   {"info": {...}}      at start and every `--info-every` samples
//!   {"metrics": {...}}   every `--interval` seconds

mod accel;
mod info;
mod metrics;
mod model;
mod parse;
mod sys;

#[cfg(test)]
mod fixture_tests;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;

use model::{Info, Metrics};

const USAGE: &str = "sysmon-collector [options]

  --interval SECS   seconds between samples, 0.5 to 86400 (default 5)
  --top N           number of processes listed (default 8)
  --root DIR        read /proc and /sys under DIR (default /)
  --info-every N    re-emit the static info every N samples, 0 = never (default 60)
  --once            print one {\"info\",\"metrics\"} object and exit
  --info            print the static info and exit
  --probe           print the GPU/NPU/thermal sources found and exit
  --out FILE        write {\"info\",\"metrics\"} to FILE (atomically) instead of stdout
  --verbose         report on stderr the files that exist but cannot be read
  --version         print the version";

#[derive(Debug, PartialEq)]
struct Args {
    interval: f64,
    top: usize,
    root: String,
    info_every: u64,
    once: bool,
    info: bool,
    probe: bool,
    verbose: bool,
    out: Option<PathBuf>,
}

/// What the command line asks for.
#[derive(Debug, PartialEq)]
enum Parsed {
    Run(Args),
    /// `--help` or `--version`: print this and exit successfully.
    Print(String),
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Parsed, String> {
    let mut a = Args {
        interval: 5.0,
        top: 8,
        root: "/".into(),
        info_every: 60,
        once: false,
        info: false,
        probe: false,
        verbose: false,
        out: None,
    };
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} expects a value"));
        match arg.as_str() {
            "--interval" => a.interval = value("--interval")?.parse().map_err(|_| "invalid --interval")?,
            "--top" => a.top = value("--top")?.parse().map_err(|_| "invalid --top")?,
            "--root" => a.root = value("--root")?,
            "--info-every" => a.info_every = value("--info-every")?.parse().map_err(|_| "invalid --info-every")?,
            "--out" => a.out = Some(PathBuf::from(value("--out")?)),
            "--once" => a.once = true,
            "--info" => a.info = true,
            "--probe" => a.probe = true,
            "--verbose" => a.verbose = true,
            "--version" | "-V" => return Ok(Parsed::Print(format!("sysmon-collector {}", env!("CARGO_PKG_VERSION")))),
            "--help" | "-h" => return Ok(Parsed::Print(USAGE.to_string())),
            other => return Err(format!("unknown option: {other}\n\n{USAGE}")),
        }
    }
    // NaN and infinity fail this test too; the upper bound keeps Duration::from_secs_f64 safe.
    if !(0.5..=86_400.0).contains(&a.interval) {
        return Err("--interval must be between 0.5 and 86400".into());
    }
    Ok(Parsed::Run(a))
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// What a line of the stream carries. Serialized as `{"info": ...}`.
#[derive(Serialize)]
struct InfoLine<'a> {
    info: &'a Info,
}

/// Serialized as `{"metrics": ...}`.
#[derive(Serialize)]
struct MetricsLine<'a> {
    metrics: &'a Metrics,
}

/// Info and metrics together (`--once`, `--out`); `written_ms` is only set for `--out`.
#[derive(Serialize)]
struct Snapshot<'a> {
    info: &'a Info,
    metrics: &'a Metrics,
    #[serde(skip_serializing_if = "Option::is_none")]
    written_ms: Option<u64>,
}

fn write_atomic<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec(value)?)?;
    std::fs::rename(&tmp, path)
}

/// Prints one line, in a single write. Returns false when stdout is closed (the parent
/// process went away).
fn emit<T: Serialize>(value: &T) -> bool {
    let mut line = match serde_json::to_vec(value) {
        Ok(line) => line,
        Err(e) => {
            eprintln!("cannot serialize: {e}");
            return true;
        }
    };
    line.push(b'\n');
    let mut out = std::io::stdout().lock();
    out.write_all(&line).and_then(|_| out.flush()).is_ok()
}

/// When the next sample is due: one interval after the previous deadline, so the time spent
/// sampling does not stretch the period. A deadline already missed (suspended board, very slow
/// disk) is not caught up with a burst: the next one is a full interval from now.
fn next_deadline(prev: Instant, interval: Duration, now: Instant) -> Instant {
    let next = prev + interval;
    if next > now {
        next
    } else {
        now + interval
    }
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(Parsed::Run(a)) => a,
        Ok(Parsed::Print(text)) => {
            println!("{text}");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let sys = sys::Sys::new(&args.root);
    let sys = if args.verbose { sys.verbose() } else { sys };

    if args.probe {
        emit(&accel::probe(&sys));
        return ExitCode::SUCCESS;
    }
    if args.info {
        emit(&info::collect(&sys));
        return ExitCode::SUCCESS;
    }

    let mut collector = metrics::Collector::new(sys.clone(), args.top);
    // Rates need two readings: the first one only primes the counters.
    collector.sample(now_ms());
    sleep(Duration::from_secs(1));

    if args.once {
        let ok = emit(&Snapshot { info: &info::collect(&sys), metrics: &collector.sample(now_ms()), written_ms: None });
        return if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }

    let interval = Duration::from_secs_f64(args.interval);
    let mut info_value = info::collect(&sys);
    let mut n: u64 = 0;
    let mut due = Instant::now();
    loop {
        let info_due = n == 0 || (args.info_every > 0 && n % args.info_every == 0);
        if info_due && n > 0 {
            info_value = info::collect(&sys);
        }
        let m = collector.sample(now_ms());
        match &args.out {
            Some(path) => {
                if let Err(e) = write_atomic(path, &Snapshot { info: &info_value, metrics: &m, written_ms: Some(now_ms()) }) {
                    eprintln!("cannot write {}: {e}", path.display());
                }
            }
            None => {
                let ok = (!info_due || emit(&InfoLine { info: &info_value })) && emit(&MetricsLine { metrics: &m });
                if !ok {
                    return ExitCode::SUCCESS;
                }
            }
        }
        n += 1;
        let now = Instant::now();
        due = next_deadline(due, interval, now);
        sleep(due.saturating_duration_since(now));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Parsed, String> {
        parse_args(args.iter().map(|s| s.to_string()))
    }

    fn run(args: &[&str]) -> Args {
        match parse(args) {
            Ok(Parsed::Run(a)) => a,
            other => panic!("expected Run, got {other:?}"),
        }
    }

    #[test]
    fn defaults() {
        let a = run(&[]);
        assert_eq!((a.interval, a.top, a.info_every), (5.0, 8, 60));
        assert_eq!(a.root, "/");
        assert!(!a.once && !a.info && !a.probe && !a.verbose);
        assert_eq!(a.out, None);
    }

    #[test]
    fn every_option() {
        let a = run(&[
            "--interval", "2.5", "--top", "3", "--root", "/tmp/fake", "--info-every", "0", "--out", "m.json", "--once", "--info",
            "--probe", "--verbose",
        ]);
        assert_eq!((a.interval, a.top, a.info_every), (2.5, 3, 0));
        assert_eq!(a.root, "/tmp/fake");
        assert_eq!(a.out, Some(PathBuf::from("m.json")));
        assert!(a.once && a.info && a.probe && a.verbose);
    }

    #[test]
    fn help_and_version_print_instead_of_running() {
        assert_eq!(parse(&["--version"]), Ok(Parsed::Print(format!("sysmon-collector {}", env!("CARGO_PKG_VERSION")))));
        assert_eq!(parse(&["-V"]), parse(&["--version"]));
        assert_eq!(parse(&["--help"]), Ok(Parsed::Print(USAGE.to_string())));
        assert!(USAGE.contains("--verbose"));
    }

    #[test]
    fn bad_command_lines_are_rejected() {
        assert!(parse(&["--nope"]).unwrap_err().starts_with("unknown option: --nope"));
        assert_eq!(parse(&["--top"]).unwrap_err(), "--top expects a value");
        assert_eq!(parse(&["--top", "many"]).unwrap_err(), "invalid --top");
        assert_eq!(parse(&["--top", "-1"]).unwrap_err(), "invalid --top");
        assert_eq!(parse(&["--interval", "fast"]).unwrap_err(), "invalid --interval");
        for bad in ["0.4", "0", "-3", "NaN", "inf", "1e30", "86401"] {
            assert_eq!(parse(&["--interval", bad]).unwrap_err(), "--interval must be between 0.5 and 86400", "{bad}");
        }
        for ok in ["0.5", "5", "86400"] {
            assert!(parse(&["--interval", ok]).is_ok(), "{ok}");
        }
    }

    #[test]
    fn deadlines_do_not_drift() {
        let t0 = Instant::now();
        let five = Duration::from_secs(5);
        // Sampling took 1.2 s: the next one is still due 5 s after the previous deadline.
        assert_eq!(next_deadline(t0, five, t0 + Duration::from_millis(1200)), t0 + five);
        // Chained, ten periods stay exactly ten intervals long.
        let mut due = t0;
        for k in 1..=10u32 {
            due = next_deadline(due, five, due + Duration::from_millis(900));
            assert_eq!(due, t0 + five * k);
        }
        // A missed deadline is not replayed as a burst.
        let late = t0 + Duration::from_secs(60);
        assert_eq!(next_deadline(t0, five, late), late + five);
        assert_eq!(next_deadline(t0, five, t0 + five), t0 + five + five);
    }

    #[test]
    fn lines_have_the_expected_shape() {
        let sys = sys::Sys::new("/definitely/not/here");
        let info = info::collect(&sys);
        let m = metrics::Collector::new(sys, 1).sample(7);
        let line = serde_json::to_value(MetricsLine { metrics: &m }).unwrap();
        assert_eq!(line.as_object().unwrap().keys().collect::<Vec<_>>(), ["metrics"]);
        assert_eq!(line["metrics"]["ts"], 7);
        assert_eq!(serde_json::to_value(InfoLine { info: &info }).unwrap().as_object().unwrap().len(), 1);
        // written_ms exists only for --out.
        let plain = serde_json::to_value(Snapshot { info: &info, metrics: &m, written_ms: None }).unwrap();
        assert_eq!(plain.as_object().unwrap().keys().collect::<Vec<_>>(), ["info", "metrics"]);
        let file = serde_json::to_value(Snapshot { info: &info, metrics: &m, written_ms: Some(9) }).unwrap();
        assert_eq!(file["written_ms"], 9);
    }

    #[test]
    fn atomic_write_replaces_the_file_and_leaves_no_temporary() {
        let dir = std::env::temp_dir().join(format!("sysmon-main-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("host-metrics.json");
        write_atomic(&path, &serde_json::json!({ "v": 1 })).unwrap();
        write_atomic(&path, &serde_json::json!({ "v": 2 })).unwrap();
        let back: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(back["v"], 2);
        assert!(!dir.join("host-metrics.tmp").exists());
        // An unwritable destination is an error, not a panic.
        assert!(write_atomic(&dir.join("missing-dir").join("x.json"), &back).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
