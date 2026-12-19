mod apply;
mod compositor;
mod config;
mod daemon;
#[cfg(test)]
mod daynight;
mod desktop;
mod effects;
mod effects_themes;
mod grade;
mod image_codec;
mod livewall;
mod livewall_cache;
mod optimize;
mod playlist;
mod process;
mod proto;
mod random;
mod restore_watch;
mod scan;
mod store;
mod surface;
mod topics;
mod transitions;
mod video;
mod verbs;
mod watch;

use std::env;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

const USAGE: &str = "usage: toren-wallpaper [daemon | wallpaper <mode> ... | depth <set|clear> ...]";

#[cfg(test)]
pub static TEST_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
#[cfg(test)]
pub struct TestEnv { key: &'static str, old: Option<std::ffi::OsString> }
#[cfg(test)]
impl TestEnv { pub fn set(key: &'static str, value: impl AsRef<std::ffi::OsStr>) -> Self { let old=std::env::var_os(key); std::env::set_var(key,value); Self{key,old} } }
#[cfg(test)]
impl Drop for TestEnv { fn drop(&mut self){if let Some(v)=self.old.take(){std::env::set_var(self.key,v);}else{std::env::remove_var(self.key);}} }

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let code = run_cli(&args, &mut io::stdout(), &mut io::stderr());
    if code != 0 {
        std::process::exit(code);
    }
}

fn run_cli(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    if args.len() == 1 && (args[0] == "-h" || args[0] == "--help") {
        let _ = writeln!(out, "{USAGE}");
        return 0;
    }
    if args.is_empty() || args[0] == "daemon" {
        return match daemon::run_daemon() {
            Ok(()) => 0,
            Err(e) => { let _ = writeln!(err, "toren-wallpaper: {e}"); 1 }
        };
    }
    match args[0].as_str() {
        "wallpaper" | "depth" => {
            let line = args.join(" ");
            match send_line(&line) {
                Err(e) => { let _ = writeln!(err, "toren-wallpaper: {e}"); 1 }
                Ok(reply) if reply.starts_with("err") => {
                    let _ = writeln!(err, "toren-wallpaper: {}", reply.strip_prefix("err ").unwrap_or(&reply)); 1
                }
                Ok(reply) => {
                    if !reply.is_empty() && reply != "ok" { let _ = writeln!(out, "{reply}"); }
                    0
                }
            }
        }
        _ => { let _ = writeln!(err, "{USAGE}"); 2 }
    }
}

fn send_line(line: &str) -> io::Result<String> {
    let path = config::socket_path();
    let mut stream = UnixStream::connect(&path).map_err(|_| io::Error::new(
        io::ErrorKind::ConnectionRefused,
        format!("daemon not reachable at {} (is `toren-wallpaper` running?)", path.display()),
    ))?;
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    stream.set_write_timeout(Some(Duration::from_secs(30)))?;
    writeln!(stream, "{line}")?;
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply)?;
    Ok(reply.trim().to_string())
}

#[cfg(test)]
mod cli_tests {
    use super::*;
    #[test]
    fn usage_and_unknown_exit_codes() {
        let mut out = Vec::new(); let mut err = Vec::new();
        assert_eq!(run_cli(&["--help".into()], &mut out, &mut err), 0);
        assert_eq!(String::from_utf8(out).unwrap().trim(), USAGE);
        assert_eq!(run_cli(&["bogus".into()], &mut Vec::new(), &mut err), 2);
    }
}
