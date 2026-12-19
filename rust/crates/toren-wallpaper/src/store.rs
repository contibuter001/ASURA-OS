use crate::config::{load_json,save_json};
use serde::{Deserialize,Serialize};
use std::collections::HashMap;
use std::path::{Path,PathBuf};
use std::sync::{Arc,Mutex};

#[derive(Clone,Debug,Default,Serialize,Deserialize,PartialEq)] pub struct Entry {
    pub key:String,pub name:String,#[serde(rename="type")] pub kind:String,pub thumb:String,#[serde(rename="thumb_sm")]pub thumb_sm:String,
    pub favourite:i32,pub hue:i32,pub sat:i32,pub richness:i32,#[serde(rename="video_file")]pub video_file:String,#[serde(rename="video_prev")]pub video_prev:String,
    pub we_id:String,pub filesize:i64,pub width:i32,pub height:i32,pub mtime:i64,#[serde(rename="apply_count")]pub apply_count:i32,
}
#[derive(Clone,Default)] pub struct Store { pub inner:Arc<Mutex<StoreState>> }
#[derive(Default)] pub struct StoreState {pub entries:HashMap<String,Entry>,pub state:HashMap<String,String>,pub dir:PathBuf}
impl Store {
    pub fn open(cache:&Path)->Self {let dir=cache.join("wallpaper");let _=std::fs::create_dir_all(&dir);let entries:HashMap<String,Entry>=load_json(&dir.join("index.json"));let state:HashMap<String,String>=load_json(&dir.join("state.json"));Self{inner:Arc::new(Mutex::new(StoreState{entries,state,dir}))}}
    fn save(s:&StoreState){save_json(&s.dir.join("index.json"),&s.entries)}
    pub fn snapshot(&self)->HashMap<String,Entry>{self.inner.lock().unwrap().entries.clone()}
    pub fn replace_all(&self,e:HashMap<String,Entry>){let mut s=self.inner.lock().unwrap();s.entries=e;Self::save(&s)}
    pub fn list(&self,favourites:bool)->Vec<Entry>{let s=self.inner.lock().unwrap();let mut out:Vec<_>=s.entries.values().filter(|e|!favourites||e.favourite!=0).cloned().collect();out.sort_by(|a,b|a.name.cmp(&b.name));out}
    pub fn get(&self,key:&str)->Option<Entry>{self.inner.lock().unwrap().entries.get(key).cloned()}
    pub fn mutate(&self,key:&str,f:impl FnOnce(&mut Entry))->bool{let mut s=self.inner.lock().unwrap();let Some(e)=s.entries.get_mut(key)else{return false};f(e);Self::save(&s);true}
    pub fn remove(&self,key:&str)->Option<Entry>{let mut s=self.inner.lock().unwrap();let v=s.entries.remove(key);if v.is_some(){Self::save(&s)}v}
    pub fn state_get(&self,key:&str)->Option<String>{self.inner.lock().unwrap().state.get(key).cloned()}
    pub fn state_set(&self,key:&str,val:Option<String>){let mut s=self.inner.lock().unwrap();if let Some(v)=val{s.state.insert(key.into(),v);}else{s.state.remove(key);}save_json(&s.dir.join("state.json"),&s.state)}
    #[cfg(test)]
    pub fn dir(&self)->PathBuf{self.inner.lock().unwrap().dir.clone()}
}

#[cfg(test)] mod tests{use super::*;#[test]fn sorted_list_and_state_persist(){let d=std::env::temp_dir().join(format!("toren-store-{}",std::process::id()));let _=std::fs::remove_dir_all(&d);let s=Store::open(&d);assert_eq!(s.dir(),d.join("wallpaper"));{let mut x=s.inner.lock().unwrap();x.entries.insert("b".into(),Entry{key:"b".into(),name:"z".into(),..Default::default()});x.entries.insert("a".into(),Entry{key:"a".into(),name:"a".into(),favourite:1,..Default::default()});}Store::save(&s.inner.lock().unwrap());assert_eq!(s.list(false)[0].key,"a");assert_eq!(s.list(true).len(),1);s.state_set("k",Some("v".into()));assert_eq!(s.state_get("k").as_deref(),Some("v"));let _=std::fs::remove_dir_all(d);}}
