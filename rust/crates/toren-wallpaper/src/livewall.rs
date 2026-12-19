use crate::config::cache_home;
use crate::compositor;
use crate::livewall_cache::livewall_cache_dir;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

pub const LIVE_DAEMON: &str = "toren-wallpaper-live";
pub const LIVE_ENC_REV: &str = "4";
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LiveShape { pub codec: &'static str, pub pix_fmt: &'static str, pub width: i32, pub fps: f64 }
pub fn player_installed() -> bool { Command::new("sh").args(["-c", "command -v toren-wallpaper-live >/dev/null 2>&1"]).status().map(|s| s.success()).unwrap_or(false) }
pub fn live_cap_width(tier: &str) -> i32 { let ceil=match tier {"low"=>1920,"high"=>3840,_=>2560}; compositor::probe_outputs().iter().map(|o|o.width).max().unwrap_or(1920).clamp(1280,ceil) }
pub fn live_fps(tier: &str, src: LiveShape) -> String { let ceil=match tier {"low"=>24.,"high"=>60.,_=>30.}; let fps=if src.fps<=0.{30.}else{src.fps.min(ceil).max(1.)}; format!("{}",(fps+0.5)as i32) }
pub fn live_direct(src: LiveShape, cap_w: i32, fps: &str) -> bool { src.codec=="h264"&&src.pix_fmt=="yuv420p"&&src.width>0&&src.width<=cap_w&&src.fps>0.&&src.fps<=fps.parse::<f64>().unwrap_or(0.)+6. }
pub fn live_fit(fit: &str) -> &'static str { if fit=="Contain" {"fit"} else {"fill"} }
fn mtime(p:&Path)->i64 { fs::metadata(p).ok().and_then(|m|m.modified().ok()).and_then(|t|t.duration_since(UNIX_EPOCH).ok()).map(|d|d.as_secs()as i64).unwrap_or(0) }
pub fn live_probe(path:&Path)->LiveShape {
    let Ok(o)=Command::new("ffprobe").args(["-v","error","-select_streams","v:0","-show_entries","stream=codec_name,pix_fmt,width,r_frame_rate","-of","default=nw=1"]).arg(path).output() else{return LiveShape::default()};
    let mut s=LiveShape::default();for l in String::from_utf8_lossy(&o.stdout).lines(){if let Some((k,v))=l.trim().split_once('='){match k {"codec_name"=>s.codec=Box::leak(v.to_string().into_boxed_str()),"pix_fmt"=>s.pix_fmt=Box::leak(v.to_string().into_boxed_str()),"width"=>s.width=v.parse().unwrap_or(0),"r_frame_rate"=>if let Some((n,d))=v.split_once('/'){let den=d.parse::<f64>().unwrap_or(0.);if den>0.{s.fps=n.parse::<f64>().unwrap_or(0.)/den;}},_=>{}}}}
    s
}
pub fn livewall_source(path:&Path,src:LiveShape,cap:i32,fps:&str)->String {
    if !path.exists(){return String::new();}if live_direct(src,cap,fps){return path.display().to_string();}
    let stem=path.file_stem().and_then(|s|s.to_str()).unwrap_or("wall");let out=livewall_cache_dir().join(format!("{stem}-{}-{cap}-{fps}-r{LIVE_ENC_REV}.mp4",mtime(path)));
    if out.exists(){return out.display().to_string();}let _=fs::create_dir_all(out.parent().unwrap_or(Path::new(".")));let tmp=PathBuf::from(format!("{}.tmp.{}.mp4",out.display(),std::process::id()));
    let vf=format!("scale='min({cap},iw)':-2:flags=bicubic");let ok=Command::new("nice").args(["-n","19","ffmpeg","-y","-v","error","-i"]).arg(path).args(["-vf",&vf,"-r",fps,"-c:v","libx264","-preset","veryfast","-crf","18","-bf","0","-threads","4","-pix_fmt","yuv420p","-an"]).arg(&tmp).status().map(|s|s.success()).unwrap_or(false);
    if ok&&tmp.exists()&&fs::rename(&tmp,&out).is_ok(){out.display().to_string()}else{let _=fs::remove_file(tmp);String::new()}
}
pub fn live_still(path:&Path,sec:f64)->String { if !path.exists(){return String::new();}let stem=path.file_stem().and_then(|s|s.to_str()).unwrap_or("wall");let s=if sec<=0.{1.}else{sec};let out=livewall_cache_dir().join(format!("{stem}-{}-still-{s:.1}.jpg",mtime(path)));if out.exists(){return out.display().to_string();}let _=fs::create_dir_all(out.parent().unwrap_or(Path::new(".")));let tmp=PathBuf::from(format!("{}.tmp.{}.jpg",out.display(),std::process::id()));let seek=format!("{s:.1}");let run=|with_seek:bool|{let mut c=Command::new("ffmpeg");c.args(["-y","-v","error"]);if with_seek{c.args(["-ss",&seek]);}c.arg("-i").arg(path).args(["-frames:v","1","-q:v","2"]).arg(&tmp).status().map(|x|x.success()).unwrap_or(false)&&tmp.exists()};if (run(true)||run(false))&&fs::rename(&tmp,&out).is_ok(){out.display().to_string()}else{let _=fs::remove_file(tmp);String::new()} }
pub fn transcode_cache_path(src:&Path,fps:i64,width:i64)->PathBuf {let stem=src.file_stem().and_then(|x|x.to_str()).unwrap_or("wall");cache_home().join("toren/wallpaper/livewall").join(format!("{stem}-{}-w{width}-f{fps}-a.mp4",mtime(src)))}
pub fn ensure_video_transcode(src:&Path,fps:i64,width:i64)->String {let out=transcode_cache_path(src,fps,width);if out.exists(){return out.display().to_string();}let _=fs::create_dir_all(out.parent().unwrap_or(Path::new(".")));let tmp=PathBuf::from(format!("{}.tmp.{}.mp4",out.display(),std::process::id()));let vf=format!("scale='min({width},iw)':-2:flags=bicubic,fps={fps}");let ok=Command::new("nice").args(["-n","19","ffmpeg","-y","-v","error","-i"]).arg(src).args(["-vf",&vf,"-c:v","libx264","-preset","veryfast","-crf","23","-bf","0","-pix_fmt","yuv420p","-c:a","aac","-b:a","128k","-ac","2"]).arg(&tmp).status().map(|x|x.success()).unwrap_or(false);if ok&&tmp.exists()&&fs::rename(&tmp,&out).is_ok(){out.display().to_string()}else{let _=fs::remove_file(tmp);String::new()}}
#[cfg(test)]mod tests{use super::*;#[test]fn live_rate_direct_and_fit(){let s=LiveShape{codec:"h264",pix_fmt:"yuv420p",width:1920,fps:30.};assert_eq!(live_fps("low",LiveShape{fps:60.,..Default::default()}),"24");assert_eq!(live_fps("medium",LiveShape{fps:59.94,..Default::default()}),"30");assert_eq!(live_fps("high",LiveShape{fps:59.94,..Default::default()}),"60");assert_eq!(live_fps("medium",LiveShape{fps:24.,..Default::default()}),"24");assert_eq!(live_fps("high",LiveShape{fps:30.,..Default::default()}),"30");assert_eq!(live_fps("high",LiveShape{fps:0.,..Default::default()}),"30");assert!(live_direct(s,2048,"30"));assert!(!live_direct(LiveShape{codec:"hevc",..s},2048,"30"));assert!(!live_direct(LiveShape{pix_fmt:"yuv420p10le",..s},2048,"30"));assert!(!live_direct(LiveShape{width:3840,..s},2048,"30"));assert!(!live_direct(LiveShape{fps:60.,..s},2048,"30"));assert_eq!(live_fit("Contain"),"fit");assert_eq!(live_fit("Cover"),"fill");}}
