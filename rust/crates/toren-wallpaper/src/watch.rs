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
