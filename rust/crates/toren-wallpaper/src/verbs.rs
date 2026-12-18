use crate::apply;
use crate::config;
use crate::daemon::Daemon;
use serde::Deserialize;
use serde_json::Value;
use std::path::{Path,PathBuf};
use std::time::{SystemTime,UNIX_EPOCH};

pub fn dispatch(d:&Daemon,line:&str)->String{let command=line.split_whitespace().next().unwrap_or("");match command{"wallpaper"=>wallpaper(d,line),"depth"=>depth(d,line),_=>format!("err unknown command: {command}")}}
fn wallpaper(d:&Daemon,line:&str)->String{if !d.config().wallpapers_enabled(){return "err wallpaper: wallpapers module is disabled".into();}let rest=line.trim().strip_prefix("wallpaper").unwrap_or("").trim();let(rest,screen)=extract_screen(rest);let mode=rest.split_whitespace().next().unwrap_or("");let outs=if screen.is_empty(){vec![]}else{vec![screen]};match mode{
"set"=>{let path=rest.strip_prefix("set").unwrap_or("").trim();if path.is_empty(){return "err wallpaper: set requires a path".into();}match apply::apply_wallpaper(d,&type_of(path),path,"set",&outs,&Default::default(),&Default::default()){Ok(())=>"ok".into(),Err(e)=>format!("err wallpaper: {e}")}},
"random"=>{let p=pick_random(d,&[],false);if !p.is_empty(){apply_result(d,&p,&outs)}else if crate::desktop::is_desktop_shell(){crate::desktop::call_desktop_ipc("wallpaperSelector","random")}else{"err wallpaper: no wallpapers available".into()}},
"next"=>{let p=pick_next(d);if p.is_empty(){"err wallpaper: no wallpapers available".into()}else{apply_result(d,&p,&outs)}},
"repaint"=>{d.surface().republish();"ok".into()},"restore"=>{d.restore_outputs();"ok".into()},"ui"=>{if d.inner.ui.ensure(){d.broadcast("toren-wallpaper.wall.toggle",serde_json::json!({}));}"ok".into()},
"resource"=>{let f:Vec<_>=rest.split_whitespace().collect();if f.len()<2||!["low","medium","high"].contains(&f[1]){return "err wallpaper: resource expects low|medium|high".into();}d.inner.cfg.lock().unwrap().resource_tier=f[1].into();config::patch_config("resource_tier",serde_json::json!(f[1]));"ok".into()},
"live-reload"=>{if d.inner.video.playing(){let _=d.restore_outputs();}else{d.surface().republish();}"ok".into()},""=>"err wallpaper: missing mode".into(),_=>format!("err wallpaper: unknown mode: {mode}")}}
fn apply_result(d:&Daemon,p:&str,outs:&[String])->String{match apply::apply_wallpaper(d,&type_of(p),p,"set",outs,&Default::default(),&Default::default()){Ok(())=>"ok".into(),Err(e)=>format!("err wallpaper: {e}")}}
fn depth(d:&Daemon,line:&str)->String{let rest=line.trim().strip_prefix("depth").unwrap_or("").trim();if rest=="clear"{d.surface().clear_depth();return "ok".into();}if let Some(body)=rest.strip_prefix("set "){#[derive(Deserialize)]struct Req{#[serde(default)]screen:String,#[serde(default)]source:String,#[serde(default)]out:String,#[serde(default)]rev:i64}return match serde_json::from_str::<Req>(body){Ok(r)=>{d.surface().set_depth(&r.screen,&r.source,&r.out,r.rev);"ok".into()},Err(e)=>format!("err depth set: {e}")};}"err depth expects set|clear".into()}
pub fn type_of(path:&str)->String{let ext=Path::new(path).extension().and_then(|x|x.to_str()).unwrap_or("").to_lowercase();if ["mp4","webm","mkv","avi","mov","gif"].contains(&ext.as_str()){"video".into()}else{"static".into()}}
pub fn is_video_path(path:&Path)->bool{type_of(&path.display().to_string())=="video"}
fn extract_screen(rest:&str)->(String,String){let Some(i)=rest.find("--screen ")else{return(rest.into(),String::new())};let tail=&rest[i+9..];let end=tail.find(' ').unwrap_or(tail.len());let screen=tail[..end].trim().to_string();let left=rest[..i].trim();let right=tail[end..].trim();(format!("{left} {right}").trim().to_string(),screen)}
fn candidate_paths(d:&Daemon,types:&[String],favourites:bool)->Vec<String>{let cfg=d.config();d.store().list(favourites).into_iter().filter(|e|types.is_empty()||types.contains(&e.kind)).map(|e|if !e.video_file.is_empty(){e.video_file}else{cfg.wallpaper_dir().join(e.name).display().to_string()}).collect()}
fn pick_random(d:&Daemon,types:&[String],favourites:bool)->String{let candidates=candidate_paths(d,types,favourites);if candidates.is_empty(){return String::new();}let current=d.current_name();let options:Vec<_>=candidates.iter().filter(|p|Path::new(p).file_name().and_then(|x|x.to_str()).unwrap_or("")!=current).collect();let list=if options.is_empty(){candidates.iter().collect()}else{options};let idx=(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos()as usize)%list.len();list[idx].clone().to_string()}
fn pick_next(d:&Daemon)->String{let mut v=candidate_paths(d,&[],false);v.sort();if v.is_empty(){return String::new();}let name=d.current_name();if let Some(i)=v.iter().position(|p|Path::new(p).file_name().and_then(|x|x.to_str())==Some(name.as_str())){v[(i+1)%v.len()].clone()}else{v[0].clone()}}
pub fn pick_random_public(d:&Daemon,types:&[String],favourites:bool)->String{pick_random(d,types,favourites)}
pub fn pick_next_public(d:&Daemon)->String{pick_next(d)}

#[cfg(test)]mod tests{use super::*;#[test]fn grammar_type_and_screen(){assert_eq!(type_of("x.gif"),"video");assert_eq!(type_of("x.PNG"),"static");assert_eq!(extract_screen("set /tmp/wall with space.png --screen DP-1"),("set /tmp/wall with space.png".into(),"DP-1".into()));let mut c=config::Config::default();c.features.wallpapers=Some(false);let d=Daemon::new(c);assert_eq!(dispatch(&d,"wallpaper random"),"err wallpaper: wallpapers module is disabled");}}
