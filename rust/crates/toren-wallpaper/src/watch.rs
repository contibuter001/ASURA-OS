use crate::daemon::Daemon;
use crate::scan::{IMAGE_EXTS,VIDEO_EXTS};
use std::collections::HashSet;
use std::hash::Hasher;
use std::path::Path;
use std::time::UNIX_EPOCH;
impl Daemon{
 pub fn library_signature(&self)->u64{let cfg=self.config();let cache=std::fs::canonicalize(cfg.cache_dir()).unwrap_or(cfg.cache_dir());let mut h=Fnv64::default();let mut seen=HashSet::new();for root in [cfg.wallpaper_dir(),cfg.video_dir()]{if !seen.insert(root.clone()){continue;}walk(&root,&root,&cache,&mut h);}h.finish()}
 pub fn watch_library(self){std::thread::spawn(move||{let mut last=self.library_signature();loop{std::thread::sleep(std::time::Duration::from_secs(3));let now=self.library_signature();if now!=last{last=now;self.rescan(false);}}});}
}
#[derive(Default)]struct Fnv64(u64);impl Hasher for Fnv64{fn finish(&self)->u64{if self.0==0{14695981039346656037}else{self.0}}fn write(&mut self,b:&[u8]){if self.0==0{self.0=14695981039346656037;}for x in b{self.0^=*x as u64;self.0=self.0.wrapping_mul(1099511628211);}}}
fn walk(root:&Path,path:&Path,cache:&Path,h:&mut Fnv64){let Ok(rd)=std::fs::read_dir(path)else{return};let mut es:Vec<_>=rd.flatten().collect();es.sort_by_key(|e|e.file_name());for e in es{let p=e.path();let name=e.file_name().to_string_lossy().to_string();if p.is_dir(){if name.starts_with('.')||std::fs::canonicalize(&p).unwrap_or(p.clone())==cache{continue;}walk(root,&p,cache,h);continue;}let ext=p.extension().and_then(|x|x.to_str()).unwrap_or("").to_lowercase();if !IMAGE_EXTS.contains(&ext.as_str())&&!VIDEO_EXTS.contains(&ext.as_str()){continue;}if let Ok(m)=e.metadata(){h.write(p.to_string_lossy().as_bytes());h.write(&[0]);let mt=m.modified().ok().and_then(|t|t.duration_since(UNIX_EPOCH).ok()).map(|d|d.as_nanos().to_string()).unwrap_or_default();h.write(mt.as_bytes());h.write(&[0]);h.write(m.len().to_string().as_bytes());h.write(&[0]);}}let _=root;}
#[cfg(test)]mod tests{
use super::*;
use crate::config::{Config,Paths};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime,UNIX_EPOCH};
fn temp(label:&str)->PathBuf{let d=std::env::temp_dir().join(format!("toren-{label}-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&d).unwrap();d}
fn write_media(p:&Path,body:&str){if let Some(d)=p.parent(){fs::create_dir_all(d).unwrap();}fs::write(p,body).unwrap();}
fn daemon_with_dirs()->(Daemon,PathBuf,PathBuf){
    let root=temp("watch-sig");
    let wall=root.join("wall");let vid=root.join("vid");let cache=root.join("cache");
    fs::create_dir_all(&wall).unwrap();fs::create_dir_all(&vid).unwrap();fs::create_dir_all(&cache).unwrap();
    let cfg=Config{paths:Paths{wallpaper:wall.display().to_string(),video_wallpaper:vid.display().to_string(),cache:cache.display().to_string()},..Default::default()};
    (Daemon::new(cfg),wall,vid)
}
#[test]
fn library_signature_tracks_media(){
    let(d,wall,vid)=daemon_with_dirs();
    let base=d.library_signature();
    assert_eq!(base,d.library_signature());
    write_media(&wall.join("new.png"),"img");
    let added=d.library_signature();
    assert_ne!(added,base);
    write_media(&vid.join("clip.mp4"),"vid");
    let with_vid=d.library_signature();
    assert_ne!(with_vid,added);
    write_media(&wall.join("notes.txt"),"text");
    assert_eq!(d.library_signature(),with_vid);
    write_media(&wall.join(".trash/old.png"),"img");
    assert_eq!(d.library_signature(),with_vid);
    fs::remove_file(wall.join("new.png")).unwrap();
    let reverted=d.library_signature();
    assert_ne!(reverted,with_vid);
    let _=fs::remove_dir_all(wall.parent().unwrap());
}
}
