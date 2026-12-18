use crate::config::resolve_path;
use crate::verbs::type_of;
use std::collections::{HashMap,HashSet};
use std::fs;
use std::path::{Path,PathBuf};
use std::time::{SystemTime,UNIX_EPOCH};

#[derive(Clone,Debug,Default)]pub struct DayNightConfig{pub enabled:bool,pub day_dir:String,pub night_dir:String,pub interval:i64,pub no_repeat:Option<bool>}
pub struct DayNightRotation{pub day_dir:PathBuf,pub night_dir:PathBuf,pub no_repeat:bool,pub day_key:String,shown:HashMap<String,HashSet<String>>,pub forced:String}
impl Default for DayNightRotation{fn default()->Self{Self{day_dir:PathBuf::new(),night_dir:PathBuf::new(),no_repeat:true,day_key:String::new(),shown:HashMap::new(),forced:String::new()}}}
impl DayNightRotation{
 pub fn start_config(&mut self,c:DayNightConfig){self.day_dir=resolve_path(&c.day_dir);self.night_dir=resolve_path(&c.night_dir);self.no_repeat=c.no_repeat.unwrap_or(true);self.shown.clear();self.day_key.clear();self.forced.clear();}
 pub fn pick(&mut self,day:bool)->String{let dir=if day{&self.day_dir}else{&self.night_dir};let clips=video_files(dir);if clips.is_empty(){return String::new();}if !self.no_repeat{return clips[random_index(clips.len())].display().to_string();}let today=SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()/86400;let key=today.to_string();if self.day_key!=key{self.day_key=key;self.shown.clear();}let pool=dir.display().to_string();let seen=self.shown.entry(pool).or_default();let unseen:Vec<_>=clips.iter().filter(|p|!seen.contains(&p.display().to_string())).collect();if unseen.is_empty(){seen.clear();}let pick=if unseen.is_empty(){&clips[random_index(clips.len())]}else{unseen[random_index(unseen.len())]};let s=pick.display().to_string();seen.insert(s.clone());s}
}
pub fn video_files(dir:&Path)->Vec<PathBuf>{let Ok(rd)=fs::read_dir(dir)else{return vec![]};let mut out:Vec<_>=rd.flatten().map(|e|e.path()).filter(|p|p.is_file()&&type_of(&p.to_string_lossy())=="video").collect();out.sort();out}
fn random_index(n:usize)->usize{if n<=1{return 0;}let seed=SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos()as usize;seed%n}
#[cfg(test)]mod tests{use super::*;use std::time::{SystemTime,UNIX_EPOCH};#[test]fn no_repeat_cycles_and_empty_pool(){let d=std::env::temp_dir().join(format!("toren-daynight-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&d).unwrap();for n in ["a.mp4","b.mp4","c.mp4"]{fs::write(d.join(n),b"x").unwrap();}let mut r=DayNightRotation::default();r.day_dir=d.clone();r.night_dir=d.clone();let mut seen=HashSet::new();for _ in 0..3{seen.insert(Path::new(&r.pick(true)).file_name().unwrap().to_string_lossy().to_string());}assert_eq!(seen.len(),3);assert!(!r.pick(true).is_empty());r.no_repeat=false;assert!(!r.pick(true).is_empty());r.day_dir=d.join("missing");assert_eq!(r.pick(true),"");let _=fs::remove_dir_all(d);}}
