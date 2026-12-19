use crate::topics::StateTopic;
use serde::{Deserialize,Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Arc,Mutex};
#[derive(Clone,Debug,Default,Serialize,Deserialize,PartialEq)] pub struct FrameEntry {
    pub path:String,pub revision:i64,pub fit:String,pub live:bool,#[serde(skip_serializing_if="is_false")] pub video:bool,#[serde(rename="videoPath",skip_serializing_if="String::is_empty")] pub video_path:String,
    pub mute:bool,pub volume:i32,pub transition:Value,pub depth:String,#[serde(rename="depthRev")] pub depth_rev:i64,
}
fn is_false(v:&bool)->bool{!*v}
#[derive(Clone,Debug,Default,Serialize,Deserialize,PartialEq)] pub struct WallFrame {pub default:FrameEntry,pub outputs:BTreeMap<String,FrameEntry>}
#[derive(Clone,Default)] pub struct WallSurface { inner:Arc<Mutex<SurfaceState>>,pub topic:StateTopic }
#[derive(Default)] struct SurfaceState {seq:i64,frame:WallFrame}
impl WallSurface {
    fn publish(&self,s:&SurfaceState){if let Ok(x)=serde_json::to_string(&s.frame){self.topic.publish(x)}}
    pub fn publish_current(&self){let s=self.inner.lock().unwrap();self.publish(&s)}
    #[cfg(test)]
    pub fn snapshot(&self)->WallFrame{self.inner.lock().unwrap().frame.clone()}
    fn fresh(&self,s:&mut SurfaceState,path:&str,fit:&str,tr:Value,live:bool,video:bool,clip:&str,mute:bool,volume:i32)->FrameEntry{s.seq+=1;FrameEntry{path:path.into(),revision:s.seq,fit:fit.into(),live,video,video_path:clip.into(),mute,volume,transition:tr,depth:String::new(),depth_rev:0}}
    pub fn show(&self,path:&str,fit:&str,tr:Value,live:bool,video:bool,clip:&str,mute:bool,volume:i32){let mut s=self.inner.lock().unwrap();s.frame.default=self.fresh(&mut s,path,fit,tr,live,video,clip,mute,volume);s.frame.outputs.clear();self.publish(&s)}
    pub fn show_output(&self,name:&str,path:&str,fit:&str,tr:Value,live:bool,video:bool){if name.is_empty(){return;}let mut s=self.inner.lock().unwrap();let e=self.fresh(&mut s,path,fit,tr,live,video,"",false,0);s.frame.outputs.insert(name.into(),e);self.publish(&s)}
    pub fn republish(&self){let mut s=self.inner.lock().unwrap();s.seq+=1;let rev=s.seq;s.frame.default.revision=rev;for e in s.frame.outputs.values_mut(){e.revision=rev;}self.publish(&s)}
    pub fn set_depth(&self,slot:&str,source:&str,out:&str,rev:i64){let mut s=self.inner.lock().unwrap();if slot.is_empty(){if s.frame.default.path!=source{return;}s.frame.default.depth=out.into();s.frame.default.depth_rev=rev;}else if let Some(e)=s.frame.outputs.get_mut(slot){if e.path!=source{return;}e.depth=out.into();e.depth_rev=rev;}else{return;}self.publish(&s)}
    pub fn clear_depth(&self){let mut s=self.inner.lock().unwrap();let mut changed=false;if !s.frame.default.depth.is_empty(){s.frame.default.depth.clear();s.frame.default.depth_rev=0;changed=true;}for e in s.frame.outputs.values_mut(){if !e.depth.is_empty(){e.depth.clear();e.depth_rev=0;changed=true;}}if changed{self.publish(&s)}}
    pub fn set_audio(&self,mute:Option<bool>,volume:Option<i32>,outputs:&[String]){let mut s=self.inner.lock().unwrap();let set=|e:&mut FrameEntry|{if let Some(v)=mute{e.mute=v;}if let Some(v)=volume{e.volume=v;}};set(&mut s.frame.default);let all=outputs.is_empty()||outputs.iter().any(|x|x=="*");for(k,e)in s.frame.outputs.iter_mut(){if all||outputs.iter().any(|x|x==k){set(e);}}self.publish(&s);}
}
