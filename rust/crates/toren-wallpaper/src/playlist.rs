use crate::config::{load_json,save_json};
use crate::store::Store;
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::collections::HashMap;
use std::path::{Path,PathBuf};
use std::sync::{Arc,Mutex};

#[derive(Clone,Debug,Default,Serialize,Deserialize,PartialEq)]pub struct Playlist{pub id:i64,pub name:String,pub kind:String,pub source:String,pub order:String,pub dwell:i64,pub position:i64,#[serde(default)]pub members:Vec<String>}
#[derive(Clone,Debug,Default,Serialize,Deserialize)]pub struct Assignment{pub output:String,pub id:i64}
#[derive(Clone,Debug,Default,Serialize,Deserialize)]pub struct PlaylistState{#[serde(default,rename="playlists")]pub lists:Vec<Playlist>,#[serde(default)]pub assignments:Vec<Assignment>,#[serde(default,rename="nextID")]pub next_id:i64}
#[derive(Clone)]pub struct PlaylistManager{pub inner:Arc<Mutex<PlaylistState>>,dir:PathBuf,pub store:Store,pub stops:Arc<Mutex<HashMap<i64,bool>>>}
impl PlaylistManager{
 pub fn new(cache:&Path,store:Store,_wall:PathBuf)->Self{let dir=cache.join("wallpaper");let mut st:PlaylistState=load_json(&dir.join("playlists.json"));if st.next_id<1{st.next_id=1;}Self{inner:Arc::new(Mutex::new(st)),dir,store,stops:Arc::new(Mutex::new(HashMap::new()))}}
 fn save(&self,s:&PlaylistState){save_json(&self.dir.join("playlists.json"),s)}
 pub fn create(&self,name:&str)->i64{let mut s=self.inner.lock().unwrap();let id=s.next_id;s.next_id+=1;s.lists.push(Playlist{id,name:name.into(),kind:"curated".into(),order:"added".into(),dwell:300,..Default::default()});self.save(&s);id}
 pub fn update(&self,id:i64,field:&str,value:&str)->bool{let mut s=self.inner.lock().unwrap();let Some(p)=s.lists.iter_mut().find(|p|p.id==id)else{return false};match field{"name"=>p.name=value.into(),"dwell"=>p.dwell=parse_dwell(value),"source"=>p.source=value.into(),"order"=>p.order=value.into(),"kind"=>p.kind=value.into(),_=>return false}let active=s.assignments.iter().any(|a|a.id==id);self.save(&s);if active{self.stops.lock().unwrap().insert(id,true);}true}
 pub fn delete(&self,id:i64)->bool{let mut s=self.inner.lock().unwrap();let n=s.lists.len();s.lists.retain(|p|p.id!=id);s.assignments.retain(|a|a.id!=id);self.stops.lock().unwrap().remove(&id);self.save(&s);n!=s.lists.len()}
 pub fn add_member(&self,id:i64,key:&str)->bool{let mut s=self.inner.lock().unwrap();let Some(p)=s.lists.iter_mut().find(|p|p.id==id)else{return false};if !p.members.iter().any(|k|k==key){p.members.push(key.into());}self.save(&s);true}
 pub fn remove_member(&self,id:i64,key:&str)->bool{let mut s=self.inner.lock().unwrap();let Some(p)=s.lists.iter_mut().find(|p|p.id==id)else{return false};p.members.retain(|k|k!=key);self.save(&s);true}
 pub fn move_member(&self,id:i64,key:&str,delta:i64)->bool{let mut s=self.inner.lock().unwrap();let Some(p)=s.lists.iter_mut().find(|p|p.id==id)else{return false};let Some(idx)=p.members.iter().position(|k|k==key)else{return false};let dst=(idx as i64+delta).clamp(0,p.members.len()as i64-1)as usize;let item=p.members.remove(idx);p.members.insert(dst,item);self.save(&s);true}
 fn resolve(&self,p:&Playlist)->Vec<String>{let mut keys=if p.kind=="smart"{let q=p.source.trim().to_lowercase();self.store.list(false).into_iter().filter(|e|q.is_empty()||e.name.to_lowercase().contains(&q)).map(|e|e.key).collect()}else{p.members.clone()};if p.order=="name"{keys.sort();}keys}
 pub fn members(&self,id:i64)->Vec<Value>{let s=self.inner.lock().unwrap();let Some(p)=s.lists.iter().find(|p|p.id==id)else{return vec![]};self.resolve(p).into_iter().map(|k|if let Some(e)=self.store.get(&k){json!({"key":e.key,"kind":e.kind,"preview":nullable(&e.video_prev),"thumb":nullable(&e.thumb),"thumb_sm":nullable(&e.thumb_sm)})}else{json!({"key":k})}).collect()}
 pub fn snapshot(&self,outputs:Vec<String>)->Value{let s=self.inner.lock().unwrap();let lists:Vec<Value>=s.lists.iter().map(|p|json!({"id":p.id,"name":p.name,"kind":if p.kind.is_empty(){"curated"}else{&p.kind},"source":if p.source.is_empty(){Value::Null}else{json!(p.source)},"order":if p.order.is_empty(){"added"}else{&p.order},"dwell":dwell_or(p.dwell),"position":p.position,"count":self.resolve(p).len()})).collect();let assigns:Vec<Value>=s.assignments.iter().map(|a|json!({"output":a.output,"id":a.id})).collect();json!({"playlists":lists,"assignments":assigns,"outputs":outputs})}
 pub fn assign(&self,output:&str,id:i64)->bool{let mut s=self.inner.lock().unwrap();if !s.lists.iter().any(|p|p.id==id){return false;}s.assignments.retain(|a|a.output!=output);s.assignments.push(Assignment{output:output.into(),id});self.stops.lock().unwrap().insert(id,true);self.save(&s);true}
 pub fn toggle(&self,output:&str,id:i64)->bool{let mut s=self.inner.lock().unwrap();if s.assignments.iter().any(|a|a.output==output&&a.id==id){s.assignments.retain(|a|a.output!=output);if !s.assignments.iter().any(|a|a.id==id){self.stops.lock().unwrap().remove(&id);}self.save(&s);true}else{drop(s);self.assign(output,id)}}
 pub fn stop(&self,id:i64){let mut s=self.inner.lock().unwrap();s.assignments.retain(|a|a.id!=id);self.stops.lock().unwrap().remove(&id);self.save(&s)}
 pub fn stop_all(&self){let mut s=self.inner.lock().unwrap();s.assignments.clear();self.stops.lock().unwrap().clear();self.save(&s)}
 #[cfg(test)]
 pub fn assigned(&self,output:&str)->Option<i64>{self.inner.lock().unwrap().assignments.iter().find(|a|a.output==output).map(|a|a.id)}
 #[cfg(test)]
 pub fn has_outputs(&self,id:i64)->bool{self.inner.lock().unwrap().assignments.iter().any(|a|a.id==id)}
 pub fn any_assigned(&self)->bool{!self.inner.lock().unwrap().assignments.is_empty()}
 #[cfg(test)]
 pub fn advance(&self,id:i64){let mut s=self.inner.lock().unwrap();let Some(i)=s.lists.iter().position(|p|p.id==id)else{return};let keys=self.resolve(&s.lists[i]);if !keys.is_empty(){s.lists[i].position=(s.lists[i].position+1).rem_euclid(keys.len()as i64);self.save(&s);}}
 pub fn play_now(&self,id:i64)->bool{self.inner.lock().unwrap().lists.iter().any(|p|p.id==id)}
 pub fn resume_all(&self){}
}
fn nullable(s:&str)->Value{if s.is_empty(){Value::Null}else{json!(s)}}
pub fn dwell_or(d:i64)->i64{if d<5{300}else{d}}
pub fn parse_dwell(s:&str)->i64{if s.trim().is_empty()||!s.trim().chars().all(|c|c.is_ascii_digit()){return 300;}dwell_or(s.trim().parse().unwrap_or(0))}
#[cfg(test)]mod tests{use super::*;use crate::store::Entry;use std::fs;use std::time::{SystemTime,UNIX_EPOCH};fn setup()->(PathBuf,PlaylistManager){let d=std::env::temp_dir().join(format!("toren-playlist-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&d).unwrap();let store=Store::open(&d);{let mut s=store.inner.lock().unwrap();for k in ["a.png","b.png","c.png"]{s.entries.insert(k.into(),Entry{key:k.into(),name:k.into(),kind:"static".into(),..Default::default()});}s.entries.insert("ocean-blue.png".into(),Entry{key:"ocean-blue.png".into(),name:"ocean-blue.png".into(),..Default::default()});s.entries.insert("ocean-deep.png".into(),Entry{key:"ocean-deep.png".into(),name:"ocean-deep.png".into(),..Default::default()});}let m=PlaylistManager::new(&d,store,d.clone());(d,m)}
#[test]fn crud_members_assign_advance_and_smart(){let(d,m)=setup();let id=m.create("Favourites");assert_eq!(id,1);assert!(m.update(id,"dwell","45"));for k in ["a.png","b.png","c.png","a.png"]{m.add_member(id,k);}assert_eq!(m.members(id).len(),3);m.move_member(id,"a.png",2);assert_eq!(m.members(id)[2]["key"],"a.png");m.remove_member(id,"b.png");assert_eq!(m.members(id).len(),2);assert!(m.assign("DP-1",id));assert_eq!(m.assigned("DP-1"),Some(id));assert!(m.stops.lock().unwrap().contains_key(&id));assert!(m.has_outputs(id));assert!(m.toggle("DP-1",id));assert_eq!(m.assigned("DP-1"),None);assert!(!m.has_outputs(id));assert!(!m.stops.lock().unwrap().contains_key(&id));m.assign("DP-1",id);m.assign("HDMI-A-1",id);m.stop(id);assert!(!m.has_outputs(id));assert!(!m.stops.lock().unwrap().contains_key(&id));assert!(m.play_now(id));assert!(!m.play_now(999));let pl=m.create("Wrap");for k in ["a.png","b.png","c.png"]{m.add_member(pl,k);}for want in [1,2,0,1]{m.advance(pl);assert_eq!(m.inner.lock().unwrap().lists.iter().find(|p|p.id==pl).unwrap().position,want);}let smart=m.create("Ocean");m.update(smart,"kind","smart");m.update(smart,"source","ocean");assert_eq!(m.members(smart).len(),2);let _=fs::remove_dir_all(d);}}
