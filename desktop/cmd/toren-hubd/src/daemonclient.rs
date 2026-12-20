use crate::error::{err, Result};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

pub fn daemon_sock() -> PathBuf {
    let base = match std::env::var("XDG_RUNTIME_DIR") {
        Ok(b) if !b.is_empty() => PathBuf::from(b),
        _ => std::env::temp_dir(),
    };
    base.join("toren-shell.sock")
}

pub fn daemon_call<T: DeserializeOwned>(method: &str, args: Option<&Value>, out: Option<&mut T>) -> Result<()> {
    let conn = UnixStream::connect(daemon_sock()).map_err(|_| {
        err("the shell daemon is not answering; is the Toren session running?")
    })?;
    conn.set_read_timeout(Some(Duration::from_secs(3)))?;
    conn.set_write_timeout(Some(Duration::from_secs(3)))?;
    let mut line = format!("call {method}");
    if let Some(a) = args {
        line.push(' ');
        line.push_str(&serde_json::to_string(a)?);
    }
    line.push('\n');
    let mut writer = conn.try_clone()?;
    writer.write_all(line.as_bytes())?;
    let mut reader = BufReader::new(conn);
    let mut reply = String::new();
    reader.read_line(&mut reply).map_err(|e| err(format!("{method}: {e}")))?;
    decode_call_reply(method, &reply, out)
}

pub fn decode_call_reply<T: DeserializeOwned>(
    method: &str,
    line: &str,
    out: Option<&mut T>,
) -> Result<()> {
    #[derive(Deserialize)]
    struct Reply {
        #[serde(default)]
        ok: bool,
        #[serde(default)]
        result: Option<Value>,
        #[serde(default)]
        error: String,
    }
    let reply: Reply = serde_json::from_str(line.trim())
        .map_err(|_| err(format!("{method}: unreadable daemon reply")))?;
    if !reply.ok {
        let msg = if reply.error.is_empty() {
            "the daemon refused the request".to_string()
        } else {
            reply.error
        };
        return Err(err(format!("{method}: {msg}")));
    }
    if let (Some(dst), Some(result)) = (out, reply.result) {
        if !result.is_null() {
            *dst = serde_json::from_value(result)
                .map_err(|_| err(format!("{method}: unreadable daemon result")))?;
        }
    }
    Ok(())
}
