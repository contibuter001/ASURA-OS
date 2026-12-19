use std::path::Path;
use std::process::Command;

pub const DESKTOP_SHELL_DIR:&str="/usr/share/toren/shell-desktop";
pub fn is_desktop_shell()->bool{Path::new(DESKTOP_SHELL_DIR).exists()}
pub fn call_desktop_ipc(target:&str,func:&str)->String{
    if std::env::var_os("ASURA_WALLPAPER_HEADLESS").is_some(){return "ok".into();}
    match Command::new("quickshell").args(["ipc","--path",DESKTOP_SHELL_DIR,"--any-display","call",target,func]).output(){Ok(o) if o.status.success()=>"ok".into(),Ok(o)=>format!("err wallpaper: the desktop did not answer: {}",String::from_utf8_lossy(&o.stdout).trim()),Err(e)=>format!("err wallpaper: the desktop did not answer: {e}")}
}
pub fn apply_desktop_wallpaper(path:&str){
    if std::env::var_os("ASURA_WALLPAPER_HEADLESS").is_some()||path.is_empty()||!is_desktop_shell(){return;}
    let script=Path::new(DESKTOP_SHELL_DIR).join("scripts/colors/switchwall.sh");if script.exists(){let _=Command::new(script).args(["--image",path]).spawn();}
}
#[cfg(test)]mod tests{use super::*;#[test]fn headless_ipc_is_stubbed(){let _lock=crate::TEST_ENV_LOCK.lock().unwrap();let _env=crate::TestEnv::set("ASURA_WALLPAPER_HEADLESS","1");assert_eq!(call_desktop_ipc("wallpaperSelector","random"),"ok");}#[test]fn absent_desktop_tree_skips_forwarding(){if Path::new(DESKTOP_SHELL_DIR).exists(){return;}assert!(!is_desktop_shell());let _lock=crate::TEST_ENV_LOCK.lock().unwrap();let _env=crate::TestEnv::set("ASURA_WALLPAPER_HEADLESS","1");apply_desktop_wallpaper("/tmp/does-not-matter.png");}}
