use crate::config::{cache_home,home};
use std::path::{Path,PathBuf};
use std::process::{Child,Command,Stdio};
use std::sync::Mutex;

pub fn headless()->bool{std::env::var_os("ASURA_WALLPAPER_HEADLESS").map(|s|!s.is_empty()).unwrap_or(false)}
pub struct ManagedProcess{qml:PathBuf,child:Mutex<Option<Child>>}
impl ManagedProcess{
 pub fn new()->Self{Self{qml:resolve_shell_qml(),child:Mutex::new(None)}}
 pub fn running(&self)->bool{let mut c=self.child.lock().unwrap();if let Some(child)=c.as_mut(){match child.try_wait(){Ok(None)=>true,_=>{*c=None;false}}}else{false}}
 pub fn launch(&self,visible:bool){if headless()||self.running(){return;}let mut c=Command::new("quickshell");c.args(["-p"]).arg(&self.qml).env("ASURA_WALLPAPER_WALL_INSTALL",self.qml.parent().unwrap_or(Path::new("/usr/share/toren/shell")));if visible{c.env("ASURA_WALLPAPER_START_VISIBLE","1");}let log=managed_log_path("wall-ui");if let Ok(f)=std::fs::File::create(log){if let Ok(e)=f.try_clone(){c.stdout(Stdio::from(e));}c.stderr(Stdio::from(f));}if let Ok(child)=c.spawn(){*self.child.lock().unwrap()=Some(child);}}
 pub fn ensure(&self)->bool{if self.running(){true}else{self.launch(true);false}}
 pub fn kill(&self){if let Some(mut c)=self.child.lock().unwrap().take(){let _=c.kill();let _=c.wait();}}
}
impl Drop for ManagedProcess{fn drop(&mut self){if let Ok(m)=self.child.get_mut(){if let Some(mut c)=m.take(){let _=c.kill();}}}}
pub fn resolve_shell_qml()->PathBuf{if let Some(p)=std::env::var_os("ASURA_WALLPAPER_QML"){return PathBuf::from(p);}for p in [PathBuf::from("wallpaper-ui.qml"),PathBuf::from("shell/wallpaper-ui.qml")]{if p.exists(){return std::fs::canonicalize(&p).unwrap_or(p);}}PathBuf::from("/usr/share/toren/shell/wallpaper-ui.qml")}
pub fn managed_log_path(label:&str)->PathBuf{let p=cache_home().join("toren/wallpaper");let _=std::fs::create_dir_all(&p);p.join(format!("{label}.log"))}
#[cfg(test)]mod tests{use super::*;#[test]fn qml_override_is_used(){let _lock=crate::TEST_ENV_LOCK.lock().unwrap();let _env=crate::TestEnv::set("ASURA_WALLPAPER_QML","/tmp/test-wall.qml");assert_eq!(resolve_shell_qml(),PathBuf::from("/tmp/test-wall.qml"));let _=home();}}
