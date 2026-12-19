//! GNOME keyring system prompter (`org.gnome.keyring.SystemPrompter`).
//!
//! Implements the `sx-aes-1` secret exchange (1536-bit MODP Diffie-Hellman,
//! HKDF-SHA256, AES-128-CBC/PKCS#7, GLib key-file framing) and the prompter
//! session state machine. The D-Bus callback calls and UI show/hide actions are
//! injected traits/callbacks so tests never touch the session bus.

use crate::{VariantValue};
use aes::Aes128;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use cipher::crypto_common::generic_array::typenum::U16;
use cipher::crypto_common::generic_array::GenericArray;
use cipher::{BlockDecrypt, BlockEncrypt, KeyInit};
use hmac::{Hmac, Mac};
use num_bigint::BigUint;
use serde_json::{json, Value};
use sha2::Sha256;
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, Cursor};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const PROMPTER_NAME: &str = "org.gnome.keyring.SystemPrompter";
pub const PROMPTER_PATH: &str = "/org/gnome/keyring/Prompter";
pub const PROMPTER_IFACE: &str = "org.gnome.keyring.internal.Prompter";
pub const CALLBACK_IFACE: &str = "org.gnome.keyring.internal.Prompter.Callback";
pub const CALLBACK_READY: &str = "PromptReady";
pub const CALLBACK_DONE: &str = "PromptDone";

pub const REPLY_YES: &str = "yes";
pub const REPLY_NO: &str = "no";
pub const ERR_PROMPT_FAILED: &str = "org.gnome.keyring.Prompter.Failed";

type Block = GenericArray<u8, U16>;

pub const SX_PROTOCOL: &str = "sx-aes-1";
pub const SX_PRIME_LEN: usize = 192;

/// 1536-bit MODP group prime (RFC 3526 group 5), identical to gcr's
/// `dh_group_1536_prime`.
const SX_PRIME_HEX: &str = concat!(
    "FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD1",
    "29024E088A67CC74020BBEA63B139B22514A08798E3404DD",
    "EF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245",
    "E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED",
    "EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3D",
    "C2007CB8A163BF0598DA48361C55D39A69163FA8FD24CF5F",
    "83655D23DCA3AD961C62F356208552BB9ED529077096966D",
    "670C354E4ABC9804F1746C08CA237327FFFFFFFFFFFFFFFF"
);

fn sx_prime() -> &'static BigUint {
    static PRIME: std::sync::OnceLock<BigUint> = std::sync::OnceLock::new();
    PRIME.get_or_init(|| BigUint::parse_bytes(SX_PRIME_HEX.as_bytes(), 16).expect("valid prime"))
}

pub fn sx_prime_bits() -> u64 {
    sx_prime().bits()
}

pub fn sx_prime_bytes() -> Vec<u8> {
    sx_prime().to_bytes_be()
}

/// The keyring secret exchange (`sx-aes-1`), byte-compatible with gcr's
/// `GcrSecretExchange`.
#[derive(Clone, Debug, Default)]
pub struct SecretExchange {
    priv_key: Option<BigUint>,
    pub_key: Option<BigUint>,
    key: Vec<u8>,
    derived: bool,
}

impl SecretExchange {
    pub fn new() -> Self {
        Self::default()
    }

    /// The 16-byte AES transport key once derived.
    pub fn key(&self) -> &[u8] {
        &self.key
    }

    pub fn is_derived(&self) -> bool {
        self.derived
    }

    /// Create the DH key pair once.
    pub fn generate(&mut self) -> Result<(), String> {
        if self.priv_key.is_some() {
            return Ok(());
        }
        let prime = sx_prime();
        let max = prime - 2u32; // [0, p-3)
        let mut buf = [0u8; SX_PRIME_LEN];
        getrandom::getrandom(&mut buf).map_err(|e| e.to_string())?;
        let k = (BigUint::from_bytes_be(&buf) % max) + 1u32; // -> [1, p-2]
        let pub_key = BigUint::from(2u32).modpow(&k, prime);
        self.priv_key = Some(k);
        self.pub_key = Some(pub_key);
        Ok(())
    }

    /// Start the exchange and return the wire string carrying our public key.
    pub fn begin(&mut self) -> Result<String, String> {
        self.generate()?;
        let pub_bytes = self
            .pub_key
            .as_ref()
            .map(|k| k.to_bytes_be())
            .unwrap_or_default();
        Ok(encode_key_file(&[("public", &B64.encode(pub_bytes))]))
    }

    /// Parse a peer wire string: derive the transport key from its public key
    /// (generating ours first if needed) and decrypt a secret when present.
    pub fn receive(&mut self, wire: &str) -> Result<Option<Vec<u8>>, String> {
        let fields = parse_key_file(wire);
        self.generate()?;
        if !self.derived {
            let peer_b64 = fields
                .get("public")
                .filter(|v| !v.is_empty())
                .ok_or_else(|| "secret exchange: missing public key".to_owned())?;
            let peer_bytes = B64
                .decode(peer_b64)
                .map_err(|e| e.to_string())?;
            let prime = sx_prime();
            let peer = BigUint::from_bytes_be(&peer_bytes);
            let shared = peer.modpow(
                self.priv_key.as_ref().expect("generated"),
                prime,
            );
            let raw = shared.to_bytes_be();
            let mut ikm = vec![0u8; SX_PRIME_LEN];
            let start = SX_PRIME_LEN.saturating_sub(raw.len());
            let copy_len = raw.len().min(SX_PRIME_LEN);
            ikm[start..start + copy_len].copy_from_slice(&raw[raw.len() - copy_len..]);
            self.key = hkdf_sha256(&ikm, None, &[], 16);
            self.derived = true;
        }
        let Some(sec_b64) = fields.get("secret") else {
            return Ok(None);
        };
        let iv_b64 = fields.get("iv").map(String::as_str).unwrap_or("");
        let iv = B64.decode(iv_b64).map_err(|e| e.to_string())?;
        let ct = B64.decode(sec_b64).map_err(|e| e.to_string())?;
        self.decrypt(&ct, &iv).map(Some)
    }

    /// Build a wire string with our public key and, when `secret` is `Some`,
    /// the encrypted secret and its IV. `receive` must have run first.
    pub fn send(&mut self, secret: Option<&[u8]>) -> Result<String, String> {
        if !self.derived {
            return Err("secret exchange: key not yet derived".into());
        }
        let pub_b64 = B64.encode(
            self.pub_key
                .as_ref()
                .map(|k| k.to_bytes_be())
                .unwrap_or_default(),
        );
        if let Some(plain) = secret {
            let (ct, iv) = self.encrypt(plain)?;
            let sec_b64 = B64.encode(ct);
            let iv_b64 = B64.encode(iv);
            Ok(encode_key_file(&[
                ("public", &pub_b64),
                ("secret", &sec_b64),
                ("iv", &iv_b64),
            ]))
        } else {
            Ok(encode_key_file(&[("public", &pub_b64)]))
        }
    }

    pub fn encrypt(&self, plain: &[u8]) -> Result<(Vec<u8>, Vec<u8>), String> {
        if self.key.len() != 16 {
            return Err("secret exchange: invalid key".into());
        }
        let cipher = Aes128::new(Block::from_slice(&self.key));
        let mut iv = [0u8; 16];
        getrandom::getrandom(&mut iv).map_err(|e| e.to_string())?;
        let padded = pkcs7_pad(plain, 16);
        let mut out = Vec::with_capacity(padded.len());
        let mut prev: Block = Block::clone_from_slice(&iv);
        for chunk in padded.chunks_exact(16) {
            let mut block: Block = Block::clone_from_slice(chunk);
            for i in 0..16 {
                block[i] ^= prev[i];
            }
            cipher.encrypt_block(&mut block);
            out.extend_from_slice(&block);
            prev = block;
        }
        Ok((out, iv.to_vec()))
    }

    pub fn decrypt(&self, ct: &[u8], iv: &[u8]) -> Result<Vec<u8>, String> {
        if iv.len() != 16 {
            return Err("secret exchange: bad iv length".into());
        }
        if ct.is_empty() || ct.len() % 16 != 0 {
            return Err("secret exchange: bad ciphertext length".into());
        }
        if self.key.len() != 16 {
            return Err("secret exchange: invalid key".into());
        }
        let cipher = Aes128::new(Block::from_slice(&self.key));
        let mut out = Vec::with_capacity(ct.len());
        let mut prev: Block = Block::clone_from_slice(iv);
        for chunk in ct.chunks_exact(16) {
            let mut block: Block = Block::clone_from_slice(chunk);
            cipher.decrypt_block(&mut block);
            for i in 0..16 {
                block[i] ^= prev[i];
            }
            out.extend_from_slice(&block);
            prev = Block::clone_from_slice(chunk);
        }
        pkcs7_unpad(&out, 16)
    }
}

/// RFC 5869 HKDF with SHA-256. A `None` salt defaults to 32 zero bytes.
pub fn hkdf_sha256(
    ikm: &[u8],
    salt: Option<&[u8]>,
    info: &[u8],
    length: usize,
) -> Vec<u8> {
    let zeros = [0u8; 32];
    let salt = salt.unwrap_or(&zeros);
    let mut extract =
        <Hmac<Sha256> as Mac>::new_from_slice(salt).expect("HMAC accepts any key length");
    extract.update(ikm);
    let prk = extract.finalize().into_bytes();

    let mut out = Vec::with_capacity(length);
    let mut prev: Vec<u8> = Vec::new();
    let mut counter: u8 = 1;
    while out.len() < length {
        let mut h = <Hmac<Sha256> as Mac>::new_from_slice(&prk).expect("HMAC key");
        h.update(&prev);
        h.update(info);
        h.update(&[counter]);
        prev = h.finalize().into_bytes().to_vec();
        out.extend_from_slice(&prev);
        counter = counter.wrapping_add(1);
    }
    out.truncate(length);
    out
}

/// Append 1..=block bytes (a full block when already aligned).
pub fn pkcs7_pad(data: &[u8], block: usize) -> Vec<u8> {
    let n = block - (data.len() % block);
    let mut out = Vec::with_capacity(data.len() + n);
    out.extend_from_slice(data);
    out.extend(std::iter::repeat(n as u8).take(n));
    out
}

pub fn pkcs7_unpad(data: &[u8], block: usize) -> Result<Vec<u8>, String> {
    let n = data.len();
    if n == 0 || n % block != 0 {
        return Err("secret exchange: bad padding".into());
    }
    let pad = usize::from(data[n - 1]);
    if pad == 0 || pad > block || pad > n {
        return Err("secret exchange: bad padding".into());
    }
    if data[n - pad..].iter().any(|b| usize::from(*b) != pad) {
        return Err("secret exchange: bad padding".into());
    }
    Ok(data[..n - pad].to_vec())
}

/// Minimal GLib key-file form gcr produces: group header then `key=value`.
pub fn encode_key_file(entries: &[(&str, &str)]) -> String {
    let mut out = format!("[{SX_PROTOCOL}]\n");
    for (key, value) in entries {
        out.push_str(key);
        out.push('=');
        out.push_str(value);
        out.push('\n');
    }
    out
}

/// Read values out of a gcr exchange string. The exchange carries one group,
/// so headers are ignored and every `key=value` line is collected.
pub fn parse_key_file(s: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for raw in s.split('\n') {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('[') || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if !key.is_empty() {
                out.insert(key.trim().to_owned(), value.trim().to_owned());
            }
        }
    }
    out
}

/// Properties accumulated across `PerformPrompt` calls on one callback.
pub type PromptProps = BTreeMap<String, VariantValue>;

pub struct PromptSession {
    callback: String,
    sender: String,
    exchange: Mutex<SecretExchange>,
    props: Mutex<PromptProps>,
    id: AtomicI64,
}

impl PromptSession {
    fn new(callback: &str, sender: &str, exchange: SecretExchange) -> Self {
        Self {
            callback: callback.to_owned(),
            sender: sender.to_owned(),
            exchange: Mutex::new(exchange),
            props: Mutex::new(PromptProps::new()),
            id: AtomicI64::new(0),
        }
    }
}

/// Callback object methods driven by the prompter.
pub trait PrompterBus: Send + Sync {
    fn prompt_ready(
        &self,
        sender: &str,
        callback: &str,
        reply: &str,
        props: &PromptProps,
        exchange: &str,
    ) -> Result<(), String>;
    fn prompt_done(&self, sender: &str, callback: &str) -> Result<(), String>;
}

/// Blocking runtime adapter for the session bus callback object.
pub struct DbusPrompterBus {
    conn: Arc<dbus::blocking::SyncConnection>,
}

impl DbusPrompterBus {
    pub fn connect_session_bus() -> Result<Self, String> {
        let conn = dbus::blocking::SyncConnection::new_session().map_err(|e| e.to_string())?;
        Ok(Self {
            conn: Arc::new(conn),
        })
    }
}

fn props_to_dbus(
    props: &PromptProps,
) -> HashMap<String, dbus::arg::Variant<Box<dyn dbus::arg::RefArg>>> {
    let mut out: HashMap<String, dbus::arg::Variant<Box<dyn dbus::arg::RefArg>>> =
        HashMap::new();
    for (key, value) in props {
        let boxed: Option<Box<dyn dbus::arg::RefArg>> = match value {
            VariantValue::String(s) | VariantValue::Path(s) => Some(Box::new(s.clone())),
            VariantValue::Bool(b) => Some(Box::new(*b)),
            VariantValue::Int32(v) => Some(Box::new(*v)),
            VariantValue::UInt32(v) => Some(Box::new(*v)),
            VariantValue::UInt64(v) => Some(Box::new(*v)),
            VariantValue::Byte(v) => Some(Box::new(*v)),
            VariantValue::StringArray(v) => Some(Box::new(v.clone())),
            VariantValue::ByteArray(v) => Some(Box::new(v.clone())),
            VariantValue::Other => None,
        };
        if let Some(b) = boxed {
            out.insert(key.clone(), dbus::arg::Variant(b));
        }
    }
    out
}

impl PrompterBus for DbusPrompterBus {
    fn prompt_ready(
        &self,
        sender: &str,
        callback: &str,
        reply: &str,
        props: &PromptProps,
        exchange: &str,
    ) -> Result<(), String> {
        let proxy = self
            .conn
            .with_proxy(sender, callback, Duration::from_secs(10));
        let dbus_props = props_to_dbus(props);
        proxy
            .method_call::<(), _, _, _>(
                CALLBACK_IFACE,
                CALLBACK_READY,
                (reply.to_owned(), dbus_props, exchange.to_owned()),
            )
            .map_err(|e| e.to_string())
    }

    fn prompt_done(&self, sender: &str, callback: &str) -> Result<(), String> {
        let proxy = self
            .conn
            .with_proxy(sender, callback, Duration::from_secs(10));
        proxy
            .method_call::<(), _, _, _>(CALLBACK_IFACE, CALLBACK_DONE, ())
            .map_err(|e| e.to_string())
    }
}

pub type ShowPromptFn =
    Arc<dyn Fn(i64, &str, &PromptProps) + Send + Sync>;
pub type HidePromptFn = Arc<dyn Fn() + Send + Sync>;
pub type MonitorFn = Arc<dyn Fn() -> String + Send + Sync>;

struct PrompterInner {
    prompts: HashMap<String, Arc<PromptSession>>,
    active: Option<Arc<PromptSession>>,
    next_id: i64,
}

/// The live keyring prompter state.
pub struct Prompter {
    bus: Option<Arc<dyn PrompterBus>>,
    inner: Mutex<PrompterInner>,
    on_show: Option<ShowPromptFn>,
    on_hide: Option<HidePromptFn>,
    monitor: Option<MonitorFn>,
}

impl Prompter {
    pub fn new(
        bus: Option<Arc<dyn PrompterBus>>,
        on_show: Option<ShowPromptFn>,
        on_hide: Option<HidePromptFn>,
        monitor: Option<MonitorFn>,
    ) -> Arc<Self> {
        Arc::new(Self {
            bus,
            inner: Mutex::new(PrompterInner {
                prompts: HashMap::new(),
                active: None,
                next_id: 0,
            }),
            on_show,
            on_hide,
            monitor,
        })
    }

    pub fn prompt_count(&self) -> usize {
        self.inner.lock().map(|g| g.prompts.len()).unwrap_or(0)
    }

    pub fn active_id(&self) -> Option<i64> {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.active.as_ref().map(|s| s.id.load(Ordering::SeqCst)))
    }

    /// `BeginPrompting`: register a client callback, seed the secret exchange,
    /// and fire `PromptReady` after 60ms so the method reply reaches the client
    /// first.
    pub fn begin_prompting(self: &Arc<Self>, callback: &str, sender: &str) -> Result<(), String> {
        self.begin_prompting_with_delay(callback, sender, Duration::from_millis(60))
    }

    pub fn begin_prompting_with_delay(
        self: &Arc<Self>,
        callback: &str,
        sender: &str,
        delay: Duration,
    ) -> Result<(), String> {
        let mut exchange = SecretExchange::new();
        let begin = exchange.begin()?;
        let sess = Arc::new(PromptSession::new(callback, sender, exchange));
        self.inner
            .lock()
            .map_err(|_| "prompter lock poisoned".to_owned())?
            .prompts
            .insert(callback.to_owned(), sess.clone());

        let bus = self.bus.clone();
        if delay.is_zero() {
            if let Some(bus) = bus {
                let _ = bus.prompt_ready(
                    &sess.sender,
                    &sess.callback,
                    "",
                    &PromptProps::new(),
                    &begin,
                );
            }
        } else {
            std::thread::spawn(move || {
                std::thread::sleep(delay);
                if let Some(bus) = bus {
                    let _ = bus.prompt_ready(
                        &sess.sender,
                        &sess.callback,
                        "",
                        &PromptProps::new(),
                        &begin,
                    );
                }
            });
        }
        Ok(())
    }

    /// `PerformPrompt`: merge changed props, finish key agreement, raise the UI.
    pub fn perform_prompt(
        &self,
        callback: &str,
        ptype: &str,
        properties: PromptProps,
        exchange: &str,
    ) -> Result<(), String> {
        let sess = {
            let g = self
                .inner
                .lock()
                .map_err(|_| "prompter lock poisoned".to_owned())?;
            g.prompts
                .get(callback)
                .cloned()
                .ok_or_else(|| "unknown prompt".to_owned())?
        };
        {
            let mut sx = sess
                .exchange
                .lock()
                .map_err(|_| "exchange lock poisoned".to_owned())?;
            sx.receive(exchange)?;
        }
        {
            let mut props = sess
                .props
                .lock()
                .map_err(|_| "props lock poisoned".to_owned())?;
            for (k, v) in properties {
                props.insert(k, v);
            }
        }
        let (id, props) = {
            let mut g = self
                .inner
                .lock()
                .map_err(|_| "prompter lock poisoned".to_owned())?;
            g.next_id += 1;
            let id = g.next_id;
            sess.id.store(id, Ordering::SeqCst);
            g.active = Some(sess.clone());
            let props = sess
                .props
                .lock()
                .map_err(|_| "props lock poisoned".to_owned())?
                .clone();
            (id, props)
        };
        if let Some(show) = &self.on_show {
            show(id, ptype, &props);
        } else {
            let mon = self.monitor.as_ref().map(|f| f()).unwrap_or_default();
            let _ = build_prompt_payload(id, ptype, &props, &mon);
        }
        Ok(())
    }

    /// `StopPrompting`: dismiss the island and ack with `PromptDone`.
    pub fn stop_prompting(&self, callback: &str) -> Result<(), String> {
        let sess = {
            let mut g = self
                .inner
                .lock()
                .map_err(|_| "prompter lock poisoned".to_owned())?;
            let sess = g.prompts.remove(callback);
            if let Some(active) = &g.active {
                if sess
                    .as_ref()
                    .map(|s| Arc::ptr_eq(s, active))
                    .unwrap_or(false)
                {
                    g.active = None;
                }
            }
            sess
        };
        if let Some(hide) = &self.on_hide {
            hide();
        }
        if let (Some(sess), Some(bus)) = (sess, &self.bus) {
            let _ = bus.prompt_done(&sess.sender, &sess.callback);
        }
        Ok(())
    }

    /// Hand the island's answer back to gnome-keyring. `action == "continue"`
    /// submits; anything else cancels. Stale ids are ignored.
    pub fn respond(&self, id: i64, action: &str, choice: bool, secret: &str) -> String {
        let sess = match self.inner.lock() {
            Ok(g) => g.active.clone(),
            Err(_) => return "err keyring: prompter lock poisoned".into(),
        };
        let Some(sess) = sess else {
            return "ok".into();
        };
        if sess.id.load(Ordering::SeqCst) != id {
            return "ok".into();
        }

        let (reply, exchange) = {
            let mut sx = match sess.exchange.lock() {
                Ok(g) => g,
                Err(_) => return "err keyring: exchange lock poisoned".into(),
            };
            if action == "continue" {
                match sx.send(Some(secret.as_bytes())) {
                    Ok(wire) => (REPLY_YES, wire),
                    Err(err) => return format!("err keyring: {err}"),
                }
            } else {
                match sx.send(None) {
                    Ok(wire) => (REPLY_NO, wire),
                    Err(err) => return format!("err keyring: {err}"),
                }
            }
        };
        let props_snapshot = sess
            .props
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        let mut ready_props = PromptProps::new();
        if !str_prop(&props_snapshot, "choice-label").is_empty() {
            ready_props.insert("choice-chosen".into(), VariantValue::Bool(choice));
        }
        if let Some(bus) = &self.bus {
            let _ = bus.prompt_ready(
                &sess.sender,
                &sess.callback,
                reply,
                &ready_props,
                &exchange,
            );
        }
        "ok".into()
    }
}

/// Decode `keyring-respond <id> <action> <choice>`. The typed secret rides the
/// following line, not this command line.
pub fn parse_keyring_respond(cmd: &str) -> Result<(i64, String, bool), String> {
    let fields: Vec<&str> = cmd.split_whitespace().collect();
    if fields.len() < 4 {
        return Err("malformed keyring response".into());
    }
    let id = fields[1]
        .parse::<i64>()
        .map_err(|_| "malformed keyring id".to_owned())?;
    Ok((id, fields[2].to_owned(), fields[3] == "1"))
}

/// Forward an island answer to the prompter (or report it is not running).
pub fn handle_keyring_respond(
    prompter: Option<&Prompter>,
    cmd: &str,
    secret: &str,
) -> String {
    let Some(prompter) = prompter else {
        return "err keyring prompter not running".into();
    };
    match parse_keyring_respond(cmd) {
        Ok((id, action, choice)) => prompter.respond(id, &action, choice, secret),
        Err(err) => format!("err {err}"),
    }
}

/// Handle one control-socket request, preserving the two-line framing: a
/// `keyring-respond ...` first line consumes the following raw secret line
/// (spaces preserved); ordinary one-line commands are untouched.
pub fn handle_control_reader<R: BufRead>(
    prompter: Option<&Prompter>,
    reader: &mut R,
) -> Option<String> {
    let mut line = String::new();
    if reader.read_line(&mut line).ok()? == 0 {
        return None;
    }
    let cmd = line.trim().to_owned();
    if cmd.starts_with("keyring-respond") {
        let mut secret = String::new();
        let _ = reader.read_line(&mut secret);
        let secret = secret.trim_end_matches(['\r', '\n']);
        return Some(handle_keyring_respond(prompter, &cmd, secret));
    }
    match cmd.as_str() {
        "ping" => Some("ok".into()),
        other => Some(format!("err unknown command: {other}")),
    }
}

/// In-memory version of [`handle_control_reader`] over a request string.
pub fn handle_control_request(prompter: Option<&Prompter>, request: &str) -> Option<String> {
    let mut cursor = Cursor::new(request.as_bytes());
    handle_control_reader(prompter, &mut cursor)
}

/// Build the JSON payload shipped to the pill island for one prompt.
pub fn build_prompt_payload(
    id: i64,
    ptype: &str,
    props: &PromptProps,
    mon: &str,
) -> Value {
    json!({
        "id": id,
        "type": ptype,
        "mon": mon,
        "title": str_prop(props, "title"),
        "message": str_prop(props, "message"),
        "description": str_prop(props, "description"),
        "warning": str_prop(props, "warning"),
        "choiceLabel": str_prop(props, "choice-label"),
        "choiceChosen": bool_prop(props, "choice-chosen"),
        "passwordNew": bool_prop(props, "password-new"),
        "continueLabel": str_prop(props, "continue-label"),
        "cancelLabel": str_prop(props, "cancel-label"),
    })
}

pub fn str_prop<'a>(props: &'a PromptProps, key: &str) -> &'a str {
    match props.get(key) {
        Some(VariantValue::String(s)) | Some(VariantValue::Path(s)) => s,
        _ => "",
    }
}

pub fn bool_prop(props: &PromptProps, key: &str) -> bool {
    matches!(props.get(key), Some(VariantValue::Bool(true)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn secret_variant(s: &str) -> VariantValue {
        VariantValue::String(s.to_owned())
    }

    #[test]
    fn secret_exchange_prime_guard() {
        assert_eq!(sx_prime_bits(), 1536);
        assert_eq!(sx_prime_bytes().len(), SX_PRIME_LEN);
    }

    #[test]
    fn secret_exchange_round_trip() {
        let secrets: Vec<Vec<u8>> = vec![
            b"hunter2".to_vec(),
            Vec::new(),
            b"a".to_vec(),
            vec![b'x'; 16],
            "pâsswörd with spaces 🔐".as_bytes().to_vec(),
        ];
        for secret in secrets {
            let mut prompter = SecretExchange::new();
            let begin = prompter.begin().unwrap();

            let mut client = SecretExchange::new();
            assert!(client.receive(&begin).unwrap().is_none());
            let client_pub = client.send(None).unwrap();

            assert!(prompter.receive(&client_pub).unwrap().is_none());
            assert_eq!(prompter.key(), client.key());

            let sealed = prompter.send(Some(&secret)).unwrap();
            let got = client.receive(&sealed).unwrap().unwrap();
            assert_eq!(got, secret);
        }
    }

    #[test]
    fn hkdf_rfc5869_vector() {
        let ikm = vec![0x0bu8; 22];
        let salt: Vec<u8> = (0u8..=12).collect();
        let info: Vec<u8> = (0xf0u8..=0xf9).collect();
        let want = hex_bytes(
            "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865",
        );
        assert_eq!(hkdf_sha256(&ikm, Some(&salt), &info, 42), want);
    }

    fn hex_bytes(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn pkcs7_round_trip_and_reject_bad_input() {
        let inputs: Vec<Vec<u8>> = vec![
            Vec::new(),
            b"a".to_vec(),
            vec![b'z'; 15],
            vec![b'z'; 16],
        ];
        for input in inputs {
            let padded = pkcs7_pad(&input, 16);
            assert!(padded.len() % 16 == 0 && !padded.is_empty());
            assert!(padded.len() > input.len());
            let out = pkcs7_unpad(&padded, 16).unwrap();
            assert_eq!(out, input);
        }
        assert!(pkcs7_unpad(&[1, 2, 3], 16).is_err());
    }

    #[test]
    fn parse_keyring_respond_table() {
        let cases = [
            ("keyring-respond 7 continue 1", Some((7, "continue", true))),
            ("keyring-respond 0 cancel 0", Some((0, "cancel", false))),
            ("keyring-respond 12 continue 0", Some((12, "continue", false))),
        ];
        for (cmd, want) in cases {
            let (id, action, choice) = parse_keyring_respond(cmd).unwrap();
            assert_eq!(Some((id, action.as_str(), choice)), want);
        }
        for bad in [
            "keyring-respond",
            "keyring-respond 7 continue",
            "keyring-respond x continue 1",
        ] {
            assert!(parse_keyring_respond(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn control_framing_reads_raw_secret_line_and_leaves_ping_alone() {
        assert_eq!(
            handle_control_request(None, "keyring-respond 7 continue 1\nhunter2 with spaces\n")
                .as_deref(),
            Some("err keyring prompter not running")
        );
        assert_eq!(
            handle_control_request(None, "ping\n").as_deref(),
            Some("ok")
        );
    }

    struct FakeBus {
        ready: Mutex<Vec<(String, String, String, PromptProps, String)>>,
        done: Mutex<Vec<(String, String)>>,
    }

    impl PrompterBus for FakeBus {
        fn prompt_ready(
            &self,
            sender: &str,
            callback: &str,
            reply: &str,
            props: &PromptProps,
            exchange: &str,
        ) -> Result<(), String> {
            self.ready.lock().unwrap().push((
                sender.to_owned(),
                callback.to_owned(),
                reply.to_owned(),
                props.clone(),
                exchange.to_owned(),
            ));
            Ok(())
        }
        fn prompt_done(&self, sender: &str, callback: &str) -> Result<(), String> {
            self.done
                .lock()
                .unwrap()
                .push((sender.to_owned(), callback.to_owned()));
            Ok(())
        }
    }

    #[test]
    fn begin_perform_respond_stop_flow() {
        let bus = Arc::new(FakeBus {
            ready: Mutex::new(Vec::new()),
            done: Mutex::new(Vec::new()),
        });
        let shown = Arc::new(Mutex::new(Vec::new()));
        let shown2 = shown.clone();
        let hidden = Arc::new(Mutex::new(0usize));
        let hidden2 = hidden.clone();
        let p = Prompter::new(
            Some(bus.clone()),
            Some(Arc::new(move |id, ptype, props| {
                shown2
                    .lock()
                    .unwrap()
                    .push((id, ptype.to_owned(), props.clone()));
            })),
            Some(Arc::new(move || *hidden2.lock().unwrap() += 1)),
            None,
        );
        p.begin_prompting_with_delay(
            "/org/gnome/keyring/Prompter/Callback/1",
            ":1.42",
            Duration::ZERO,
        )
        .unwrap();
        assert_eq!(p.prompt_count(), 1);

        let begin = bus.ready.lock().unwrap()[0].4.clone();
        assert!(begin.starts_with("[sx-aes-1]\npublic="));

        let mut client = SecretExchange::new();
        client.receive(&begin).unwrap();
        let client_pub = client.send(None).unwrap();

        let mut props = PromptProps::new();
        props.insert("title".into(), secret_variant("Unlock"));
        props.insert("choice-label".into(), secret_variant("Remember"));
        props.insert("password-new".into(), VariantValue::Bool(true));
        p.perform_prompt(
            "/org/gnome/keyring/Prompter/Callback/1",
            "password",
            props,
            &client_pub,
        )
        .unwrap();
        assert_eq!(p.active_id(), Some(1));
        let shown = shown.lock().unwrap();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].0, 1);
        assert_eq!(str_prop(&shown[0].2, "title"), "Unlock");

        let reply = p.respond(1, "continue", true, "hunter2");
        assert_eq!(reply, "ok");
        {
            let ready = bus.ready.lock().unwrap();
            assert_eq!(ready.len(), 2);
            let (sender, callback, reply_word, ready_props, sealed) = &ready[1];
            assert_eq!(sender, ":1.42");
            assert_eq!(callback, "/org/gnome/keyring/Prompter/Callback/1");
            assert_eq!(reply_word, REPLY_YES);
            assert_eq!(
                ready_props.get("choice-chosen"),
                Some(&VariantValue::Bool(true))
            );
            let secret = client.receive(sealed).unwrap().unwrap();
            assert_eq!(secret, b"hunter2");
        }

        // Stale id is ignored.
        assert_eq!(p.respond(999, "continue", false, "x"), "ok");
        assert_eq!(bus.ready.lock().unwrap().len(), 2);

        p.stop_prompting("/org/gnome/keyring/Prompter/Callback/1")
            .unwrap();
        assert_eq!(p.prompt_count(), 0);
        assert_eq!(p.active_id(), None);
        assert_eq!(*hidden.lock().unwrap(), 1);
        assert_eq!(bus.done.lock().unwrap().len(), 1);
    }

    #[test]
    fn cancel_and_unknown_callback_paths() {
        let bus = Arc::new(FakeBus {
            ready: Mutex::new(Vec::new()),
            done: Mutex::new(Vec::new()),
        });
        let p = Prompter::new(Some(bus.clone()), None, None, None);
        assert_eq!(
            p.perform_prompt("missing", "password", PromptProps::new(), "x"),
            Err("unknown prompt".into())
        );
        p.begin_prompting_with_delay("cb", ":1.1", Duration::ZERO)
            .unwrap();
        let begin = bus.ready.lock().unwrap()[0].4.clone();
        let mut client = SecretExchange::new();
        client.receive(&begin).unwrap();
        let client_pub = client.send(None).unwrap();
        p.perform_prompt("cb", "password", PromptProps::new(), &client_pub)
            .unwrap();
        let id = p.active_id().unwrap();
        assert_eq!(p.respond(id, "cancel", false, ""), "ok");
        let ready = bus.ready.lock().unwrap();
        assert_eq!(ready.len(), 2);
        assert_eq!(ready[1].2, REPLY_NO);
        assert!(client.receive(&ready[1].4).unwrap().is_none());
    }

    #[test]
    fn payload_fields_match_ui_contract() {
        let mut props = PromptProps::new();
        props.insert("title".into(), secret_variant("Title"));
        props.insert("message".into(), secret_variant("Message"));
        props.insert("description".into(), secret_variant("Desc"));
        props.insert("warning".into(), secret_variant("Warn"));
        props.insert("choice-label".into(), secret_variant("Choice"));
        props.insert("choice-chosen".into(), VariantValue::Bool(true));
        props.insert("password-new".into(), VariantValue::Bool(true));
        props.insert("continue-label".into(), secret_variant("Go"));
        props.insert("cancel-label".into(), secret_variant("Stop"));
        let payload = build_prompt_payload(7, "password", &props, "DP-1");
        assert_eq!(payload["id"], 7);
        assert_eq!(payload["type"], "password");
        assert_eq!(payload["mon"], "DP-1");
        assert_eq!(payload["title"], "Title");
        assert_eq!(payload["choiceLabel"], "Choice");
        assert_eq!(payload["choiceChosen"], true);
        assert_eq!(payload["passwordNew"], true);
        assert_eq!(payload["continueLabel"], "Go");
        assert_eq!(payload["cancelLabel"], "Stop");
    }
}
