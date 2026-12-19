use serde::Deserialize;
use std::process::Command;
#[cfg(test)]
use std::sync::{Mutex,OnceLock};

#[derive(Clone,Debug,Default,Deserialize,PartialEq)] pub struct Output { #[serde(default)] pub name:String,#[serde(default)] pub width:i32,#[serde(default)] pub height:i32,#[serde(default)] pub scale:f64,#[serde(default)] pub focused:bool,#[serde(default)] pub disabled:bool }
pub fn parse_monitors(raw:&[u8])->Result<Vec<Output>,serde_json::Error>{
    let mons:Vec<Output>=serde_json::from_slice(raw)?; Ok(mons.into_iter().filter_map(|mut m| {if m.disabled||m.width<=0||m.height<=0||m.name.is_empty(){None}else{if m.scale<=0.{m.scale=1.};Some(m)}}).collect())
}
pub fn running()->bool { std::env::var("HYPRLAND_INSTANCE_SIGNATURE").map(|s|!s.is_empty()).unwrap_or(false)&&Command::new("hyprctl").arg("--help").output().is_ok() }
#[cfg(test)]
static PINNED:OnceLock<Mutex<Option<Vec<Output>>>>=OnceLock::new();
#[cfg(test)]pub fn pin_outputs(v:Vec<Output>){*PINNED.get_or_init(||Mutex::new(None)).lock().unwrap()=Some(v);}
#[cfg(test)]pub fn clear_pinned_outputs(){*PINNED.get_or_init(||Mutex::new(None)).lock().unwrap()=None;}
pub fn probe_outputs()->Vec<Output>{ #[cfg(test)]if let Some(v)=PINNED.get_or_init(||Mutex::new(None)).lock().unwrap().clone(){return v;} if !running(){return vec![];} let o=Command::new("hyprctl").args(["-j","monitors"]).output(); o.ok().and_then(|x|parse_monitors(&x.stdout).ok()).unwrap_or_default() }
pub fn caps()->serde_json::Value { serde_json::json!({"name":"hyprland","supports":[]}) }
#[cfg(test)] mod tests{use super::*;#[test]fn monitor_parser_filters_disabled_and_normalizes_scale(){let raw=br#"[{"name":"eDP-1","width":2560,"height":1440,"scale":1.6,"focused":true},{"name":"HDMI-A-1","width":1920,"height":1080,"scale":0},{"name":"DP-9","width":0,"height":0,"scale":1,"disabled":true}]"#;let x=parse_monitors(raw).unwrap();assert_eq!(x.len(),2);assert!(x[0].focused);assert_eq!(x[1].scale,1.);}}
