use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Config {
    #[serde(default)] pub matugen: Matugen,
    #[serde(default)] pub resource_tier: String,
    #[serde(default, rename = "restoreOnStartup")] pub restore_on_startup: Option<bool>,
    #[serde(default)] pub features: Features,
    #[serde(default)] pub paths: Paths,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Matugen {
    #[serde(default)] pub mode: String,
    #[serde(default, rename = "schemeType")] pub scheme_type: String,
    #[serde(default, rename = "colorIndex")] pub color_index: u32,
    #[serde(default, rename = "videoFrame")] pub video_frame: f64,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Features { pub wallpapers: Option<bool>, pub matugen: Option<bool> }
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Paths { pub wallpaper: String, #[serde(rename="videoWallpaper")] pub video_wallpaper: String, pub cache: String }

pub fn home() -> PathBuf { env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/")) }
pub fn state_home() -> PathBuf { env::var_os("XDG_STATE_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/state")) }
pub fn config_home() -> PathBuf { env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config")) }
pub fn toren_config_dir() -> PathBuf { config_home().join("toren") }
pub fn config_path() -> PathBuf { toren_config_dir().join("toren-wallpaper.json") }
pub fn cache_home() -> PathBuf { env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".cache")) }
pub fn socket_path() -> PathBuf { env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp")).join("toren-wallpaper.sock") }
pub fn wall_config_dir() -> PathBuf {
    env::var_os("ASURA_WALLPAPER_WALL_CONFIG").map(PathBuf::from)
        .unwrap_or_else(|| env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config")).join("toren-wallpaper-wall"))
}
pub fn resolve_path(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/") { home().join(rest) } else { PathBuf::from(p) }
}
pub fn load_json<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> T {
    fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}
pub fn save_json<T: Serialize>(path: &Path, value: &T) {
    if let Ok(bytes) = serde_json::to_vec(value) {
        let tmp = PathBuf::from(format!("{}.tmp", path.display()));
        if fs::write(&tmp, bytes).is_ok() { let _ = fs::rename(tmp, path); }
    }
}
pub fn load_config() -> Config {
    let mut c: Config = load_json(&config_path());
    if c.matugen.mode.is_empty() { c.matugen.mode = "dark".into(); }
    if c.matugen.scheme_type.is_empty() { c.matugen.scheme_type = "scheme-tonal-spot".into(); }
    if c.resource_tier.is_empty() { c.resource_tier = "medium".into(); }
    c
}
impl Config {
    pub fn wallpaper_dir(&self) -> PathBuf {
        if !self.paths.wallpaper.is_empty() { return resolve_path(&self.paths.wallpaper); }
        let names = ["Wallpapers", "wallpapers", "Wallpaper", "wallpaper"];
        for name in names { let p=home().join("Pictures").join(name); if dir_has_files(&p) { return p; } }
        for p in ["/usr/share/toren/backgrounds", "/usr/share/backgrounds/toren", "/usr/share/backgrounds"] { let p=PathBuf::from(p); if dir_has_files(&p) { return p; } }
        for name in names { let p=home().join("Pictures").join(name); if p.is_dir() { return p; } }
        home().join("Pictures/Wallpapers")
    }
    pub fn video_dir(&self) -> PathBuf {
        if !self.paths.video_wallpaper.is_empty() { return resolve_path(&self.paths.video_wallpaper); }
        let live=home().join("Pictures/livewalls"); if live.is_dir() { live } else { self.wallpaper_dir() }
    }
    pub fn cache_dir(&self) -> PathBuf { if !self.paths.cache.is_empty() { resolve_path(&self.paths.cache) } else { cache_home().join("toren/wallpaper") } }
    pub fn wallpapers_enabled(&self) -> bool { self.features.wallpapers.unwrap_or(true) }
    pub fn restore_enabled(&self) -> bool { self.restore_on_startup.unwrap_or(true) }
    pub fn video_frame(&self) -> f64 { if self.matugen.video_frame <= 0. { 1. } else { self.matugen.video_frame } }
}
fn dir_has_files(dir: &Path) -> bool { fs::read_dir(dir).ok().map(|it| it.filter_map(Result::ok).any(|e| !e.path().is_dir())).unwrap_or(false) }
pub fn load_raw_map(path: &Path) -> Map<String, Value> { load_json(path) }
pub fn patch_config(key: &str, value: Value) {
    let path=config_path(); let mut raw=load_raw_map(&path);
    if key == "videoFrame" {
        let mut m=raw.get("matugen").and_then(Value::as_object).cloned().unwrap_or_default(); m.insert(key.into(),value); raw.insert("matugen".into(),Value::Object(m));
    } else { raw.insert(key.into(),value); }
    let _=fs::create_dir_all(toren_config_dir());
    if let Ok(s)=serde_json::to_vec_pretty(&raw) { let tmp=PathBuf::from(format!("{}.tmp",path.display())); if fs::write(&tmp,s).is_ok(){let _=fs::rename(tmp,path);} }
}
pub fn content_fit() -> String {
    let shell: Value=load_json(&toren_config_dir().join("shell.json"));
    let fit=shell.pointer("/wallpaper/content_fit").and_then(Value::as_str).unwrap_or("Cover");
    if ["Contain","Cover","Fill","ScaleDown","Center","Tile"].contains(&fit) { fit.into() } else { "Cover".into() }
}
#[derive(Clone,Debug)] pub struct WallTune { pub engine:String,pub enabled:bool,pub transcode:bool,pub trans_fps:i64,pub trans_width:i64 }
pub fn wall_prefs() -> WallTune {
    let shell:Value=load_json(&toren_config_dir().join("shell.json")); let w=shell.get("wallpaper").unwrap_or(&Value::Null);
    let mut p=WallTune{engine:"toren-wallpaper".into(),enabled:true,transcode:false,trans_fps:24,trans_width:1920};
    if w.get("video_engine").and_then(Value::as_str)==Some("in_shell"){p.engine="in_shell".into();}
    if let Some(v)=w.get("video_enabled").and_then(Value::as_bool){p.enabled=v;} if let Some(v)=w.get("video_transcode").and_then(Value::as_bool){p.transcode=v;}
    if let Some(v)=w.get("video_transcode_fps").and_then(Value::as_i64).filter(|v|*v>0){p.trans_fps=v;} if let Some(v)=w.get("video_transcode_width").and_then(Value::as_i64).filter(|v|*v>0){p.trans_width=v;}
    if p.engine!="in_shell" && !crate::livewall::player_installed(){p.engine="in_shell".into();} p
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)] pub struct WallAudio { pub mute:bool,pub volume:i32 }
pub fn wall_audio_defaults() -> WallAudio {
    let v:Value=load_json(&wall_config_dir().join("config.json")); let mut a=WallAudio{mute:true,volume:100};
    if let Some(x)=v.get("wallpaperMute").and_then(Value::as_bool){a.mute=x;} if let Some(x)=v.get("wallpaperVolume").and_then(Value::as_f64){a.volume=clamp_volume(x.round() as i32);} a
}
pub fn effective_audio(key:&str,mute:&std::collections::HashMap<String,bool>,volume:&std::collections::HashMap<String,i32>,def:WallAudio)->WallAudio { WallAudio{mute:*mute.get(key).unwrap_or(&def.mute),volume:clamp_volume(*volume.get(key).unwrap_or(&def.volume))} }
pub fn clamp_volume(v:i32)->i32 { v.clamp(0,100) }

#[cfg(test)] mod tests { use super::*; #[test] fn path_and_defaults(){ let c=Config::default(); assert_eq!(c.video_frame(),1.); assert!(c.wallpapers_enabled()); assert_eq!(resolve_path("~/x"),home().join("x")); } }
