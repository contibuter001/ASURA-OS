use crate::config::{config_home,home,load_json};
use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64,Ordering};

pub const TRANSITION_DURATION_MS:i32=2200;
pub const TRANSITION_RANDOM:&str="random";
#[derive(Clone,Copy,Debug)]struct Preset{name:&'static str,kind:&'static str,angle:f64,wave:f64,pos:&'static str,bezier:[f64;4],edge:f64}
const PRESETS:&[Preset]=&[
Preset{name:"silk_fade",kind:"fade",angle:0.,wave:0.,pos:"",bezier:[0.65,0.,0.35,1.],edge:0.},
Preset{name:"diagonal_silk",kind:"wipe",angle:30.,wave:0.,pos:"",bezier:[0.16,1.,0.3,1.],edge:0.0333},Preset{name:"dream_curtain",kind:"wipe",angle:90.,wave:0.,pos:"",bezier:[0.83,0.,0.17,1.],edge:0.2833},Preset{name:"liquid_ribbon",kind:"wave",angle:45.,wave:0.07,pos:"",bezier:[0.76,0.,0.24,1.],edge:0.1},
Preset{name:"iris_open",kind:"center",angle:0.,wave:0.,pos:"",bezier:[0.22,1.,0.36,1.],edge:0.0667},Preset{name:"corner_bloom",kind:"grow",angle:0.,wave:0.,pos:"bottom-left",bezier:[0.16,1.,0.3,1.],edge:0.1},Preset{name:"spotlight_rise",kind:"grow",angle:0.,wave:0.,pos:"bottom",bezier:[0.,0.55,0.45,1.],edge:0.1},Preset{name:"wander_iris",kind:"any",angle:0.,wave:0.,pos:"",bezier:[0.25,1.,0.5,1.],edge:0.0667},Preset{name:"vignette_close",kind:"outer",angle:0.,wave:0.,pos:"",bezier:[0.65,0.,0.35,1.],edge:0.1},
Preset{name:"celeste_veil",kind:"fade",angle:0.,wave:0.,pos:"",bezier:[0.34,0.88,0.34,1.],edge:0.},Preset{name:"comet_streak",kind:"wipe",angle:135.,wave:0.,pos:"",bezier:[0.05,0.7,0.1,1.],edge:0.0667},Preset{name:"aurora_ripple",kind:"wave",angle:120.,wave:0.06,pos:"",bezier:[0.31,0.94,0.34,1.],edge:0.1333},Preset{name:"starfall_bloom",kind:"grow",angle:0.,wave:0.,pos:"top",bezier:[0.2,0.,0.,1.],edge:0.0667},
Preset{name:"mosaic_swell",kind:"pixelate",angle:0.,wave:0.,pos:"",bezier:[0.65,0.,0.35,1.],edge:0.},Preset{name:"ember_burn",kind:"dissolve",angle:0.,wave:0.,pos:"",bezier:[0.76,0.,0.24,1.],edge:0.2},Preset{name:"pond_wake",kind:"ripple",angle:0.,wave:0.,pos:"",bezier:[0.22,1.,0.36,1.],edge:0.1167},Preset{name:"glass_scatter",kind:"shatter",angle:0.,wave:0.,pos:"",bezier:[0.05,0.7,0.1,1.],edge:0.},Preset{name:"signal_tear",kind:"glitch",angle:0.,wave:0.,pos:"",bezier:[0.65,0.,0.35,1.],edge:0.},Preset{name:"cathode_wink",kind:"crt",angle:0.,wave:0.,pos:"",bezier:[0.83,0.,0.17,1.],edge:0.},Preset{name:"shutter_sweep",kind:"stripes",angle:24.,wave:0.,pos:"",bezier:[0.25,1.,0.5,1.],edge:0.1},Preset{name:"wax_descent",kind:"melt",angle:0.,wave:0.,pos:"",bezier:[0.83,0.,0.17,1.],edge:0.},Preset{name:"page_turn",kind:"peel",angle:0.,wave:0.,pos:"",bezier:[0.16,1.,0.3,1.],edge:0.0667},
];
const SHADERS:&[&str]=&["pixelate","iris","liquid-ripple","wave-warp","glitch","voronoi-shatter","heat-melt","plasma-flow","ink-splash","smoke","chromatic-bloom","inkwell-drop","pixelfade-wave","soft-warp-fade","zoom-blur-pull","flyeye","mosaic-tumble","crosswarp","morph","bounce","circle-crop","colour-distance","crossfade","crazy-parametric","directional","directional-scaled","edge-transition","glitch-displace","overexposure","polka-dots-curtain","puzzle-right","static-fade","crosshatch","directional-wipe","fadecolor","parametric-glitch","perlin","polar-function","randomsquares"];
#[derive(Clone,Debug,Serialize)]pub struct PickedTransition{pub name:String,pub kind:String,pub angle:f64,#[serde(rename="waveAmp")]pub wave_amp:f64,#[serde(rename="originX")]pub origin_x:f64,#[serde(rename="originY")]pub origin_y:f64,pub bezier:[f64;4],#[serde(rename="edgeSoftness")]pub edge_softness:f64,#[serde(rename="durationMs")]pub duration_ms:i32,pub seed:f64,#[serde(skip_serializing_if="String::is_empty")]pub shader:String}
static RNG:AtomicU64=AtomicU64::new(0x9e3779b97f4a7c15);
fn random()->f64{let mut x=RNG.fetch_add(0x9e3779b97f4a7c15,Ordering::Relaxed);x^=x>>12;x^=x<<25;x^=x>>27;((x.wrapping_mul(0x2545f4914f6cdd1d)>>11)as f64)/(1u64<<53)as f64}
fn wall_config()->PathBuf{let p=std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(||home().join(".config"));p.join("toren-wallpaper-wall/config.json")}
#[derive(Default)]struct UITransition{enabled:Option<bool>,shader:String,duration_ms:i32}
fn prefs()->UITransition{let v:Value=load_json(&wall_config());let x=&v["transition"];UITransition{enabled:x.get("enabled").and_then(Value::as_bool),shader:x.get("shader").and_then(Value::as_str).unwrap_or("random").to_string(),duration_ms:x.get("durationMs").and_then(Value::as_i64).filter(|x|(50..=10000).contains(x)).unwrap_or(600)as i32}}
fn resolve(p:Preset)->PickedTransition{let (x,y)=match p.pos{"top"=>(0.5,0.),"bottom"=>(0.5,1.),"left"=>(0.,0.5),"right"=>(1.,0.5),"top-left"=>(0.,0.),"top-right"=>(1.,0.),"bottom-left"=>(0.,1.),"bottom-right"=>(1.,1.),_ if p.kind=="any"=>(random(),random()),_=>(0.5,0.5)};PickedTransition{name:p.name.into(),kind:p.kind.into(),angle:p.angle,wave_amp:p.wave,origin_x:x,origin_y:y,bezier:p.bezier,edge_softness:p.edge,duration_ms:TRANSITION_DURATION_MS,seed:random(),shader:String::new()}}
fn named(name:&str)->Option<Preset>{PRESETS.iter().copied().find(|p|p.name==name)}
pub fn transition_for(last:&mut isize,mode:&str)->Option<PickedTransition>{
    if mode=="init"||mode=="live-reload"{return None;}
    let p=prefs();
    if p.enabled==Some(false){return None;}
    if p.shader==TRANSITION_RANDOM{return pick_merged(last,p.duration_ms);}
    if SHADERS.contains(&p.shader.as_str()){return Some(PickedTransition{name:"skwd".into(),kind:"skwd".into(),angle:0.,wave_amp:0.,origin_x:0.,origin_y:0.,bezier:[0.;4],edge_softness:0.,duration_ms:p.duration_ms,seed:random(),shader:p.shader});}
    if let Some(x)=named(&p.shader){return Some(resolve(x));}
    if let Some(x)=named(&p.shader_shell_pin()){return Some(resolve(x));}
    pick_reveal(last)
}
fn pick_merged(last:&mut isize,duration_ms:i32)->Option<PickedTransition>{
    let total=SHADERS.len()+PRESETS.len();
    if total==0{return None;}
    let mut i=(random()*total as f64)as usize;
    if total>1&&i as isize==*last{i=(i+1+(random()*(total-1)as f64)as usize)%total;}
    *last=i as isize;
    if i<SHADERS.len(){Some(PickedTransition{name:"skwd".into(),kind:"skwd".into(),angle:0.,wave_amp:0.,origin_x:0.,origin_y:0.,bezier:[0.;4],edge_softness:0.,duration_ms,seed:random(),shader:SHADERS[i].into()})}else{Some(resolve(PRESETS[i-SHADERS.len()]))}
}
fn pick_reveal(last:&mut isize)->Option<PickedTransition>{
    let total=PRESETS.len();
    if total==0{return None;}
    let mut i=(random()*total as f64)as usize;
    if total>1&&i as isize==*last{i=(i+1+(random()*(total-1)as f64)as usize)%total;}
    *last=i as isize;
    Some(resolve(PRESETS[i]))
}
impl UITransition{fn shader_shell_pin(&self)->String{let v:Value=load_json(&config_home().join("toren/shell.json"));v.pointer("/wallpaper/transition_preset").and_then(Value::as_str).unwrap_or(TRANSITION_RANDOM).to_string()}}
#[cfg(test)]
pub fn transition_names()->Vec<&'static str>{PRESETS.iter().map(|p|p.name).collect()}
#[cfg(test)]mod tests{use super::*;use std::fs;use std::time::{SystemTime,UNIX_EPOCH};fn config(shader:&str)->(PathBuf,crate::TestEnv){let d=std::env::temp_dir().join(format!("toren-trans-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));let p=d.join("toren-wallpaper-wall/config.json");fs::create_dir_all(p.parent().unwrap()).unwrap();fs::write(&p,serde_json::json!({"transition":{"enabled":true,"shader":shader}}).to_string()).unwrap();let env=crate::TestEnv::set("XDG_CONFIG_HOME",&d);(p,env)}#[test]fn merged_pool_resolves_pinned_and_random_engines(){let _lock=crate::TEST_ENV_LOCK.lock().unwrap();let(_p,_env)=config("morph");let mut last=-1;let a=transition_for(&mut last,"switch").unwrap();assert_eq!(a.shader,"morph");let(_p,_env)=config("silk_fade");let b=transition_for(&mut last,"switch").unwrap();assert_eq!(b.name,"silk_fade");assert_eq!(b.kind,"fade");assert!(transition_names().contains(&"silk_fade"));let(_p,_env2)=config("random");let mut shader=false;let mut reveal=false;for _ in 0..400{let t=transition_for(&mut last,"switch").unwrap();if t.shader.is_empty(){reveal=true}else{shader=true}if shader&&reveal{break;}}assert!(shader&&reveal);let(_p,_env3)=config("not-a-transition");let u=transition_for(&mut last,"switch").unwrap();assert!(u.shader.is_empty());assert!(!u.name.is_empty());}}
