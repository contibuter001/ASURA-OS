use std::{env, fs, os::unix::net::UnixStream, path::PathBuf, time::Duration};
use serde::{Serialize,Deserialize};
#[allow(non_upper_case_globals)] pub const ProviderHyprland: &str = "hyprland";
#[derive(Clone,Debug,Default,Eq,PartialEq,Serialize,Deserialize)]
pub struct Detection { pub name:String,pub live:bool,pub source:String }
pub fn detect()->Detection {
    if let Ok(forced)=env::var("ASURA_WM") { let forced=forced.trim().to_owned(); if !forced.is_empty(){return Detection{name:forced.clone(),live:forced==ProviderHyprland&&hyprland_live(),source:"ASURA_WM".into()};} }
    if let Ok(sig)=env::var("HYPRLAND_INSTANCE_SIGNATURE") { if !sig.is_empty()&&hyprland_socket_alive(&sig){return Detection{name:ProviderHyprland.into(),live:true,source:"HYPRLAND_INSTANCE_SIGNATURE".into()};} }
    if !hyprland_live_signature().is_empty(){return Detection{name:ProviderHyprland.into(),live:true,source:"runtime dir".into()};}
    Detection{name:ProviderHyprland.into(),live:false,source:"default".into()}
}
pub(crate) fn hypr_run_dir()->PathBuf{env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(||PathBuf::from("/tmp")).join("hypr")}
pub(crate) fn hyprland_socket_alive(sig:&str)->bool{
    #[cfg(test)] { if let Some(f)=SOCKET_MOCK.get().and_then(|m|m.lock().ok().and_then(|v|v.clone())) { return f(sig); } }
    !sig.is_empty()&&unix_socket_alive(&hypr_run_dir().join(sig).join(".socket.sock"))
}
// Unix sockets have no std connect-timeout helper, so a bounded local connect is done via a short-lived thread.
fn unix_socket_alive(path:&std::path::Path)->bool {
    use std::sync::mpsc; use std::thread;
    let path=path.to_owned(); let (tx,rx)=mpsc::channel();
    let _=thread::spawn(move||{let _=tx.send(UnixStream::connect(path).is_ok());});
    rx.recv_timeout(Duration::from_millis(200)).unwrap_or(false)
}
pub(crate) fn hyprland_live_signature()->String{
    let Ok(entries)=fs::read_dir(hypr_run_dir()) else{return String::new()};
    let mut dirs:Vec<_>=entries.flatten().collect();
    dirs.sort_by_key(|e|e.file_name());
    let mut best=String::new();let mut best_modified=None;
    for e in dirs{let Ok(ft)=e.file_type() else{continue};if !ft.is_dir(){continue}let sig=e.file_name().to_string_lossy().into_owned();let p=e.path().join(".socket.sock");let Ok(meta)=fs::metadata(&p) else{continue};if !hyprland_socket_alive(&sig){continue}let modified=meta.modified().ok();if best.is_empty()||modified>best_modified{best=sig;best_modified=modified;}}
    best
}
pub(crate) fn ensure_hyprland_signature(){let sig=env::var("HYPRLAND_INSTANCE_SIGNATURE").unwrap_or_default();if !sig.is_empty()&&hyprland_socket_alive(&sig){return}let live=hyprland_live_signature();if !live.is_empty(){env::set_var("HYPRLAND_INSTANCE_SIGNATURE",live);}}
pub(crate) fn hyprland_live()->bool{ensure_hyprland_signature();let sig=env::var("HYPRLAND_INSTANCE_SIGNATURE").unwrap_or_default();!sig.is_empty()&&hyprland_socket_alive(&sig)}
pub(crate) fn hyprland_event_socket()->Option<PathBuf>{let sig=env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;if sig.is_empty(){return None}let mut c=Vec::new();if let Some(rt)=env::var_os("XDG_RUNTIME_DIR"){c.push(PathBuf::from(rt).join("hypr").join(&sig).join(".socket2.sock"));}c.push(PathBuf::from("/tmp/hypr").join(&sig).join(".socket2.sock"));c.iter().find(|p|p.exists()).cloned().or_else(||c.into_iter().next())}
#[cfg(test)] static SOCKET_MOCK:std::sync::OnceLock<std::sync::Mutex<Option<std::sync::Arc<dyn Fn(&str)->bool+Send+Sync>>>>=std::sync::OnceLock::new();
#[cfg(test)] pub(crate) fn set_socket_mock(f:Option<std::sync::Arc<dyn Fn(&str)->bool+Send+Sync>>){*SOCKET_MOCK.get_or_init(||std::sync::Mutex::new(None)).lock().unwrap()=f;}

#[cfg(test)]mod tests{
 use super::*;use std::{env,fs,path::PathBuf,sync::{Arc,MutexGuard},time::{SystemTime,UNIX_EPOCH}};
 struct EnvGuard{_lock:MutexGuard<'static,()>,vars:Vec<(&'static str,Option<std::ffi::OsString> )>}
 impl Drop for EnvGuard{fn drop(&mut self){set_socket_mock(None);for(k,v)in self.vars.drain(..){if let Some(v)=v{env::set_var(k,v)}else{env::remove_var(k)}}}}
 fn setup()->EnvGuard{let lock=crate::TEST_LOCK.lock().unwrap_or_else(|e|e.into_inner());let vars=["ASURA_WM","HYPRLAND_INSTANCE_SIGNATURE","XDG_RUNTIME_DIR","PATH"].iter().map(|k|(*k,env::var_os(k))).collect();EnvGuard{_lock:lock,vars}}
 fn temp()->PathBuf{let n=SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();let p=env::temp_dir().join(format!("toren-detect-{}-{n}",std::process::id()));fs::create_dir_all(&p).unwrap();p}
 #[test]fn defaults_to_hyprland_not_live(){let _g=setup();let rt=temp();env::set_var("ASURA_WM","");env::set_var("HYPRLAND_INSTANCE_SIGNATURE","");env::set_var("XDG_RUNTIME_DIR",&rt);set_socket_mock(Some(Arc::new(|_|false)));let d=detect();assert_eq!(d.name,ProviderHyprland);assert!(!d.live);let _=fs::remove_dir_all(rt);}
 #[test]fn forced_provider_is_not_live(){let _g=setup();env::set_var("ASURA_WM","testwm");let d=detect();assert_eq!(d.name,"testwm");assert!(!d.live);assert_eq!(d.source,"ASURA_WM");}
 #[test]fn stale_signature_is_not_proof_of_life(){let _g=setup();let rt=temp();env::set_var("ASURA_WM","");env::set_var("XDG_RUNTIME_DIR",&rt);env::set_var("HYPRLAND_INSTANCE_SIGNATURE","long-gone");set_socket_mock(Some(Arc::new(|_|false)));assert!(!detect().live);let _=fs::remove_dir_all(rt);}
 #[test]fn finds_live_instance_in_runtime_directory(){let _g=setup();let rt=temp();env::set_var("ASURA_WM","");env::set_var("HYPRLAND_INSTANCE_SIGNATURE","");env::set_var("XDG_RUNTIME_DIR",&rt);fs::create_dir_all(rt.join("hypr/abc")).unwrap();fs::write(rt.join("hypr/abc/.socket.sock"),[]).unwrap();set_socket_mock(Some(Arc::new(|s|s=="abc")));let d=detect();assert!(d.live);assert_eq!(d.source,"runtime dir");let _=fs::remove_dir_all(rt);}
 #[test]fn named_unknown_provider_has_no_executable(){let _g=setup();let path=temp();env::set_var("PATH",&path);assert!(!crate::Client::open_named("does-not-exist").available());assert_eq!(crate::Client::open_named("").caps().unwrap_err().kind,crate::WmErrorKind::NoProvider);let _=fs::remove_dir_all(path);}
 #[test]fn stale_signature_rebinds_to_live_runtime_instance(){let _g=setup();let rt=temp();env::set_var("XDG_RUNTIME_DIR",&rt);for sig in ["stale","live"]{fs::create_dir_all(rt.join("hypr").join(sig)).unwrap();fs::write(rt.join("hypr").join(sig).join(".socket.sock"),[]).unwrap();}env::set_var("HYPRLAND_INSTANCE_SIGNATURE","stale");set_socket_mock(Some(Arc::new(|s|s=="live")));ensure_hyprland_signature();assert_eq!(env::var("HYPRLAND_INSTANCE_SIGNATURE").unwrap(),"live");assert!(hyprland_event_socket().unwrap().ends_with("hypr/live/.socket2.sock"));let _=fs::remove_dir_all(rt);}
}
