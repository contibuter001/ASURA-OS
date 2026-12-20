use crate::config::{self,WallAudio};
use crate::daemon::Daemon;
use crate::livewall::{live_still,ensure_video_transcode,transcode_cache_path};
use crate::process::headless;
use serde_json::{json,Map,Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path,PathBuf};
use std::sync::Arc;

pub fn apply_wallpaper(d:&Daemon,kind:&str,path:&str,mode:&str,outputs:&[String],mute:&HashMap<String,bool>,volume:&HashMap<String,i32>)->Result<(),String>{
    if path.is_empty(){return Err("missing 'path' parameter".into());}let src=Path::new(path);if !src.is_file(){return Err(format!("wallpaper not readable: {}",path));}
    let fit=config::content_fit();let video=kind=="video";let mut paint=path.to_string();let prefs=config::wall_prefs();if video{let still=live_still(src,d.config().video_frame());if !still.is_empty(){paint=still;}}
    let name=src.file_name().unwrap_or_default().to_string_lossy().to_string();let stem=src.file_stem().unwrap_or_default().to_string_lossy().to_string();let key=key_for(d,&name,&stem);
    if video&&prefs.engine=="in_shell"{
        if d.inner.video.playing(){d.inner.video.stop();}let mut clip=path.to_string();if !prefs.enabled{clip.clear();}else if let Some(e)=d.inner.store.get(&key).filter(|e|!e.video_file.is_empty()&&e.video_file!=path){clip=e.video_file.clone();let s=live_still(Path::new(&clip),d.config().video_frame());if !s.is_empty(){paint=s;}}else if prefs.transcode{let cached=transcode_cache_path(src,prefs.trans_fps,prefs.trans_width);if cached.exists(){clip=cached.display().to_string();let s=live_still(&cached,d.config().video_frame());if !s.is_empty(){paint=s;}}else{clip.clear();let p=src.to_path_buf();let outs=outputs.to_vec();let d2=d.clone();let fps=prefs.trans_fps;let width=prefs.trans_width;std::thread::spawn(move||{if !ensure_video_transcode(&p,fps,width).is_empty(){let _=apply_wallpaper(&d2,"video",&p.display().to_string(),"live-reload",&outs,&HashMap::new(),&HashMap::new());}});}}
        let audio=frame_audio(outputs,mute,volume);d.inner.surface.show(&paint,&fit,Value::Null,false,true,&clip,audio.mute,audio.volume);d.set_current(&name);save_outputs(d,outputs,kind,path,mute,volume);let _=d.inner.store.mutate(&key,|e|e.apply_count+=1);d.broadcast("toren-wallpaper.wall.applied",json!({"type":kind,"name":name,"path":path,"we_id":"","key":stem}));return Ok(());
    }
    if !video&&d.inner.video.playing(){d.inner.video.stop();}
    let transition=if mode=="init"||mode=="live-reload"{Value::Null}else{serde_json::to_value(d.transition_for(mode)).unwrap_or(Value::Null)};
    let live=video&&paint==path;
    if video{let outputs_for=outputs.to_vec();let d2=d.clone();let paint2=paint.clone();let fit2=fit.clone();let cb:Arc<dyn Fn(bool)+Send+Sync>=Arc::new(move|is_live|{if outputs_for.is_empty()||outputs_for.iter().any(|x|x=="*"){d2.inner.surface.show(&paint2,&fit2,Value::Null,is_live,true,"",false,0);}else{for o in &outputs_for{d2.inner.surface.show_output(o,&paint2,&fit2,Value::Null,is_live,true);}}});d.inner.video.play(outputs.to_vec(),path.into(),crate::livewall::live_fit(&fit).into(),d.config().resource_tier.clone(),Some(cb));}
    if outputs.is_empty()||outputs.iter().any(|x|x=="*"){d.inner.surface.show(&paint,&fit,transition,live,video,"",false,0);}else{for out in outputs{d.inner.surface.show_output(out,&paint,&fit,transition.clone(),live,video);}}
    d.set_current(&name);save_outputs(d,outputs,kind,path,mute,volume);let _=d.inner.store.mutate(&key,|e|e.apply_count+=1);d.broadcast("toren-wallpaper.wall.applied",json!({"type":kind,"name":name,"path":path,"we_id":"","key":stem}));if !headless()&&crate::desktop::is_desktop_shell(){let p=paint.clone();std::thread::spawn(move||crate::desktop::apply_desktop_wallpaper(&p));}Ok(())
}
fn key_for(d:&Daemon,name:&str,key:&str)->String{if d.inner.store.get(key).is_some(){return key.into();}d.inner.store.list(false).into_iter().find(|e|Path::new(&e.name).file_name().and_then(|x|x.to_str())==Some(name)).map(|e|e.key).unwrap_or_else(||key.into())}
fn frame_audio(outputs:&[String],mute:&HashMap<String,bool>,volume:&HashMap<String,i32>)->WallAudio{let key=outputs.first().filter(|_|!outputs.is_empty()&&!outputs.iter().any(|x|x=="*")).map(String::as_str).unwrap_or("*");config::effective_audio(key,mute,volume,config::wall_audio_defaults())}
fn save_outputs(d:&Daemon,outputs:&[String],kind:&str,path:&str,mute:&HashMap<String,bool>,volume:&HashMap<String,i32>){let mut state=d.outputs_state_raw();let keys:Vec<String>=if outputs.is_empty()||outputs.iter().any(|x|x=="*"){state.clear();vec!["*".into()]}else{state.remove("*");outputs.to_vec()};let def=config::wall_audio_defaults();for k in keys{let a=config::effective_audio(&k,mute,volume,def);state.insert(k,Map::from_iter([("type".into(),json!(kind)),("path".into(),json!(path)),("mute".into(),json!(a.mute)),("volume".into(),json!(a.volume))]));}d.save_outputs_raw(&state)}
pub fn sync_wall_state(state:&HashMap<String,Map<String,Value>>){let path=config::state_home().join("toren-wallpaper");let _=fs::create_dir_all(config::state_home());let selected=state.get("*").and_then(|e|e.get("path")).and_then(Value::as_str).filter(|s|!s.is_empty()).map(str::to_owned).or_else(||{let mut keys:Vec<_>=state.keys().collect();keys.sort();keys.into_iter().filter_map(|k|state[k].get("path").and_then(Value::as_str).filter(|s|!s.is_empty()).map(str::to_owned)).next()}).unwrap_or_default();let _=fs::write(path,format!("{selected}\n"));}
const WEBP_HEAL_REV:&str="1";
// heal_animated_webp reclassifies webps an older classifier promoted to video.
// A single-frame webp becomes a still again and the stored choice drops its
// video type; a genuinely animated webp keeps its video type. The revision
// flag makes the pass a no-op on later boots.
pub fn heal_animated_webp(d:&Daemon){
    if d.store().state_get("webpHealRev").as_deref()==Some(WEBP_HEAL_REV){return;}
    let cfg=d.config();
    let mut healed=0usize;
    for e in d.store().list(false){
        if e.kind!="video"||!Path::new(&e.name).extension().and_then(|x|x.to_str()).map(|x|x.eq_ignore_ascii_case("webp")).unwrap_or(false){continue;}
        let src=cfg.wallpaper_dir().join(&e.name);
        if !src.is_file()||scan::is_animated_image(&src){continue;}
        let _=d.store().mutate(&e.key,|en|{en.kind="static".into();en.video_file.clear();});
        healed+=1;
    }
    let cache=cfg.cache_dir();
    let outputs_path=cache.join("outputs.json");
    let mut outputs:HashMap<String,Map<String,Value>>=config::load_json(&outputs_path);
    let mut changed=false;
    for e in outputs.values_mut(){
        let path=e.get("path").and_then(Value::as_str).unwrap_or("").to_string();
        let is_video=e.get("type").and_then(Value::as_str)==Some("video");
        let is_webp=Path::new(&path).extension().and_then(|x|x.to_str()).map(|x|x.eq_ignore_ascii_case("webp")).unwrap_or(false);
        if is_video&&is_webp&&Path::new(&path).is_file()&&!scan::is_animated_image(Path::new(&path)){
            e.insert("type".into(),json!("static"));
            changed=true;
        }
    }
    if changed{
        let _=fs::create_dir_all(&cache);
        config::save_json(&outputs_path,&outputs);
        sync_wall_state(&outputs);
    }
    if healed>0||changed{eprintln!("toren-wallpaper: reclassified {healed} static webp(s) off the video path");}
    d.store().state_set("webpHealRev",Some(WEBP_HEAL_REV.into()));
}
pub fn default_wallpaper(d:&Daemon)->PathBuf{let dir=d.config().wallpaper_dir();if dir.join("wallhaven-jeeq.png").exists(){return dir.join("wallhaven-jeeq.png");}let Ok(entries)=fs::read_dir(&dir)else{return PathBuf::new()};let mut names:Vec<_>=entries.flatten().filter_map(|e|{let n=e.file_name().to_string_lossy().to_string();let ext=e.path().extension().and_then(|x|x.to_str()).unwrap_or("").to_lowercase();if e.path().is_file()&&!n.starts_with('.')&&scan::IMAGE_EXTS.contains(&ext.as_str())&&!crate::verbs::is_video_path(&e.path()){Some(n)}else{None}}).collect();names.sort();names.first().map(|n|dir.join(n)).unwrap_or_default()}
pub fn apply_default_wallpaper(d:&Daemon){let mut pick=settings_wallpaper();if pick.is_empty(){pick=default_wallpaper(d).display().to_string();}if !pick.is_empty(){if let Err(e)=apply_wallpaper(d,"static",&pick,"init",&[],&HashMap::new(),&HashMap::new()){eprintln!("toren-wallpaper: default wallpaper {pick}: {e}");}}}
fn settings_wallpaper()->String{if headless(){return String::new();}settings_wallpaper_with(|schema,key|CommandGet::get(schema,key))}
fn settings_wallpaper_with(mut get:impl FnMut(&str,&str)->String)->String{let scheme=get("org.toren.desktop","color-scheme");let keys=if scheme.contains("dark"){["wallpaper-path-dark","wallpaper-path"]}else{["wallpaper-path","wallpaper-path-dark"]};for key in keys{let raw=get("org.toren.shell",key);let trimmed=raw.trim_matches(['\'','"',' ']);let v=trimmed.strip_prefix("file://").unwrap_or(trimmed).to_string();let p=percent_decode(&v);if p.starts_with('/')&&Path::new(&p).is_file()&&!crate::verbs::is_video_path(Path::new(&p)){return p;}}String::new()}
struct CommandGet;impl CommandGet{fn get(schema:&str,key:&str)->String{std::process::Command::new("gsettings").args(["get",schema,key]).output().ok().filter(|x|x.status.success()).map(|x|String::from_utf8_lossy(&x.stdout).trim().into()).unwrap_or_default()}}
fn percent_decode(s:&str)->String{let b=s.as_bytes();let mut out=Vec::new();let mut i=0;while i<b.len(){if b[i]==b'%'&&i+2<b.len(){if let Ok(v)=u8::from_str_radix(std::str::from_utf8(&b[i+1..i+3]).unwrap_or(""),16){out.push(v);i+=3;continue;}}out.push(b[i]);i+=1;}String::from_utf8_lossy(&out).into_owned()}
fn file_exists(s:&str)->bool{Path::new(s).is_file()}
fn entry_audio(e:&Map<String,Value>,def:WallAudio)->WallAudio{WallAudio{mute:e.get("mute").and_then(Value::as_bool).unwrap_or(def.mute),volume:e.get("volume").and_then(Value::as_i64).map(|v|config::clamp_volume(v as i32)).unwrap_or(def.volume)}}
pub fn restore_outputs(d:&Daemon)->(usize,usize){let _lock=d.inner.restore_lock.lock().unwrap();let state:HashMap<String,Map<String,Value>>=d.outputs_state_raw();let want=state.values().filter(|e|e.get("path").and_then(Value::as_str).map(|s|!s.is_empty()).unwrap_or(false)).count();let fit=config::content_fit();let mut applied=0;let mut restored=String::new();let prefs=config::wall_prefs();let entries:Vec<(String,Map<String,Value>)>=if let Some(e)=state.get("*"){vec![("*".to_string(),e.clone())]}else{state.iter().map(|(k,v)|(k.clone(),v.clone())).collect()};for(out,e)in entries{let path=e.get("path").and_then(Value::as_str).unwrap_or("");if path.is_empty()||!file_exists(path){continue;}let kind=e.get("type").and_then(Value::as_str).unwrap_or("static");let video=kind=="video";let mut paint=path.to_string();if video{let s=live_still(Path::new(path),d.config().video_frame());if !s.is_empty(){paint=s;}}
    if video&&prefs.engine=="in_shell"{let clip=if prefs.enabled{path}else{""};let audio=entry_audio(&e,config::wall_audio_defaults());if out=="*"{d.inner.surface.show(&paint,&fit,Value::Null,false,true,clip,audio.mute,audio.volume);}else{d.inner.surface.show_output(&out,&paint,&fit,Value::Null,false,true);} }
    else {if out=="*"{d.inner.surface.show(&paint,&fit,Value::Null,video&&paint==path,video,"",false,0);}else{d.inner.surface.show_output(&out,&paint,&fit,Value::Null,video&&paint==path,video);}if video{d.inner.video.play(if out=="*"{vec![]}else{vec![out.clone()]},path.into(),crate::livewall::live_fit(&fit).into(),d.config().resource_tier.clone(),None);}}
    restored=Path::new(path).file_name().unwrap_or_default().to_string_lossy().to_string();applied+=1;}
    if !restored.is_empty(){d.set_current(&restored);eprintln!("toren-wallpaper: auto-restored wallpaper: {restored}");}sync_wall_state(&state);(want,applied)}
pub fn migrate_legacy_outputs(d:&Daemon){let cur:HashMap<String,Map<String,Value>>=d.outputs_state_raw();if cur.values().any(|e|e.get("path").and_then(Value::as_str).map(|p|!p.is_empty()).unwrap_or(false)){return;}#[derive(serde::Deserialize,Default)]struct Legacy{default:String,#[serde(default)]outputs:HashMap<String,String>}let old:Legacy=config::load_json(&config::state_home().join("toren-wallpaper.json"));let def=config::wall_audio_defaults();let mut state:HashMap<String,Map<String,Value>>=HashMap::new();if !old.default.is_empty(){state.insert("*".into(),out_entry(&old.default,&def));}else{for(k,p)in old.outputs{if !p.is_empty(){state.insert(k,out_entry(&p,&def));}}}if state.is_empty(){return;}d.save_outputs_raw(&state);eprintln!("toren-wallpaper: migrated the pre-split wallpaper choice into outputs.json");}
fn out_entry(path:&str,def:&WallAudio)->Map<String,Value>{Map::<String,Value>::from_iter([("type".into(),json!(if crate::verbs::is_video_path(Path::new(path)){"video"}else{"static"})),("path".into(),json!(path)),("mute".into(),json!(def.mute)),("volume".into(),json!(def.volume))])}
pub fn outputs_state(d:&Daemon)->Value{d.outputs_state()}
pub fn set_audio(d:&Daemon,mute:Option<bool>,volume:Option<i32>,outputs:&[String]){let mut s:HashMap<String,Map<String,Value>>=d.outputs_state_raw();for(k,e)in s.iter_mut(){if !outputs.is_empty()&&!outputs.iter().any(|x|x==k){continue;}if let Some(v)=mute{e.insert("mute".into(),json!(v));}if let Some(v)=volume{e.insert("volume".into(),json!(config::clamp_volume(v)));}}d.save_outputs_raw(&s);d.inner.surface.set_audio(mute,volume.map(config::clamp_volume),outputs);}

use crate::scan;
#[cfg(test)]mod tests{use super::*;use crate::config::Config;use crate::store::Entry;use std::time::{SystemTime,UNIX_EPOCH};fn temp()->PathBuf{let p=std::env::temp_dir().join(format!("toren-apply-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&p).unwrap();p}
#[test]fn state_sync_restore_and_default_selection(){let _lock=crate::TEST_ENV_LOCK.lock().unwrap();let root=temp();let _home=crate::TestEnv::set("HOME",&root);let _state=crate::TestEnv::set("XDG_STATE_HOME",root.join("state"));let _config=crate::TestEnv::set("XDG_CONFIG_HOME",root.join("config"));let _cache=crate::TestEnv::set("XDG_CACHE_HOME",root.join("cache"));let _headless=crate::TestEnv::set("ASURA_WALLPAPER_HEADLESS","1");let mut c=Config::default();c.paths.cache=root.join("cache").display().to_string();c.paths.wallpaper=root.join("walls").display().to_string();fs::create_dir_all(&c.wallpaper_dir()).unwrap();let pic=c.wallpaper_dir().join("b.png");crate::image_codec::write_png(&crate::image_codec::RgbaImage::new(2,2),&pic).unwrap();fs::write(c.wallpaper_dir().join("0.gif"),b"x").unwrap();let d=Daemon::new(c);assert_eq!(default_wallpaper(&d),pic);apply_wallpaper(&d,"static",pic.to_str().unwrap(),"init",&[],&HashMap::new(),&HashMap::new()).unwrap();assert_eq!(fs::read_to_string(root.join("state/toren-wallpaper")).unwrap().trim(),pic.to_str().unwrap());assert_eq!(restore_outputs(&d),(1,1));let _=fs::remove_dir_all(root);}
fn isolated()->(PathBuf,Vec<crate::TestEnv>){
    let root=temp();
    let envs=vec![
        crate::TestEnv::set("HOME",&root),
        crate::TestEnv::set("XDG_STATE_HOME",root.join("state")),
        crate::TestEnv::set("XDG_CONFIG_HOME",root.join("config")),
        crate::TestEnv::set("XDG_CACHE_HOME",root.join("cache")),
        crate::TestEnv::set("ASURA_WALLPAPER_HEADLESS","1"),
    ];
    (root,envs)
}
fn daemon_at(root:&Path,wall:&Path)->Daemon{
    let mut c=Config::default();
    c.paths.cache=root.join("cache").display().to_string();
    c.paths.wallpaper=wall.display().to_string();
    let _=fs::create_dir_all(c.cache_dir());
    Daemon::new(c)
}
fn write_state(d:&Daemon,entries:&[(&str,&str)]){
    let def=config::wall_audio_defaults();
    let mut state:HashMap<String,Map<String,Value>>=HashMap::new();
    for (slot,path) in entries{
        let kind=if crate::verbs::is_video_path(Path::new(path)){"video"}else{"static"};
        state.insert((*slot).into(),Map::from_iter([
            ("type".into(),json!(kind)),
            ("path".into(),json!(path)),
            ("mute".into(),json!(def.mute)),
            ("volume".into(),json!(def.volume)),
        ]));
    }
    config::save_json(&d.config().cache_dir().join("outputs.json"),&state);
}
fn png_at(path:&Path){
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    crate::image_codec::write_png(&crate::image_codec::RgbaImage::new(4,4),path).unwrap();
}
#[test]
fn restore_retries_until_file_present(){
    let _lock=crate::TEST_ENV_LOCK.lock().unwrap();
    let(root,_envs)=isolated();
    let d=daemon_at(&root,&root.join("walls"));
    let pic=root.join("late/wall.png");
    write_state(&d,&[("*",&pic.display().to_string())]);
    assert_eq!(restore_outputs(&d),(1,0));
    assert_eq!(d.surface().snapshot().default.path,"");
    png_at(&pic);
    assert_eq!(restore_outputs(&d),(1,1));
    assert_eq!(d.surface().snapshot().default.path,pic.display().to_string());
    let _=fs::remove_dir_all(root);
}
#[test]
fn restore_fallback_paints_default_and_records(){
    let _lock=crate::TEST_ENV_LOCK.lock().unwrap();
    let(root,_envs)=isolated();
    let walls=root.join("walls");
    let def=png_at_path(&walls,"fallback.png");
    let d=daemon_at(&root,&walls);
    let dead=root.join("gone/gone.png");
    write_state(&d,&[("*",&dead.display().to_string())]);
    d.restore_fallback();
    assert_eq!(d.surface().snapshot().default.path,def.display().to_string());
    let state=d.outputs_state_raw();
    assert_eq!(state["*"]["path"],json!(def.display().to_string()));
    let _=fs::remove_dir_all(root);
}
fn png_at_path(dir:&Path,name:&str)->PathBuf{let p=dir.join(name);png_at(&p);p}
#[test]
fn restore_fallback_leaves_live_choice(){
    let _lock=crate::TEST_ENV_LOCK.lock().unwrap();
    let(root,_envs)=isolated();
    let walls=root.join("walls");
    png_at(&walls.join("fallback.png"));
    let pic=root.join("chosen/chosen.png");
    png_at(&pic);
    let d=daemon_at(&root,&walls);
    write_state(&d,&[("*",&pic.display().to_string())]);
    d.restore_fallback();
    assert_eq!(d.surface().snapshot().default.path,pic.display().to_string());
    assert_eq!(d.outputs_state_raw()["*"]["path"],json!(pic.display().to_string()));
    let _=fs::remove_dir_all(root);
}
#[test]
fn restore_no_choice_is_not_pending(){
    let _lock=crate::TEST_ENV_LOCK.lock().unwrap();
    let(root,_envs)=isolated();
    let d=daemon_at(&root,&root.join("walls"));
    assert_eq!(restore_outputs(&d),(0,0));
    let _=fs::remove_dir_all(root);
}
#[test]
fn migrate_legacy_outputs_once_without_clobbering(){
    let _lock=crate::TEST_ENV_LOCK.lock().unwrap();
    let(root,_envs)=isolated();
    let walls=root.join("walls");
    let pic=png_at_path(&walls,"old.png");
    let d=daemon_at(&root,&walls);
    let state_dir=config::state_home();
    fs::create_dir_all(&state_dir).unwrap();
    fs::write(state_dir.join("toren-wallpaper.json"),json!({"default":pic.display().to_string(),"outputs":{}}).to_string()).unwrap();
    d.migrate_legacy_outputs();
    assert_eq!(restore_outputs(&d),(1,1));
    assert_eq!(d.surface().snapshot().default.path,pic.display().to_string());
    let newer=png_at_path(&walls,"new.png");
    write_state(&d,&[("*",&newer.display().to_string())]);
    d.migrate_legacy_outputs();
    assert_eq!(restore_outputs(&d),(1,1));
    assert_eq!(d.surface().snapshot().default.path,newer.display().to_string());
    let _=fs::remove_dir_all(root);
}
#[test]
fn default_wallpaper_picks_first_static(){
    let _lock=crate::TEST_ENV_LOCK.lock().unwrap();
    let(root,_envs)=isolated();
    let walls=root.join("wall");
    let d=daemon_at(&root,&walls);
    assert_eq!(default_wallpaper(&d),PathBuf::new());
    fs::create_dir_all(walls.join("sub")).unwrap();
    assert_eq!(default_wallpaper(&d),PathBuf::new());
    for name in ["0-clip.mp4","1-anim.gif",".hidden.png","aardvark.jpg","zebra.png"]{fs::write(walls.join(name),b"x").unwrap();}
    fs::write(walls.join("sub/0-nested.png"),b"x").unwrap();
    assert_eq!(default_wallpaper(&d),walls.join("aardvark.jpg"));
    let _=fs::remove_dir_all(root);
}
#[test]
fn apply_default_wallpaper_paints_and_persists(){
    let _lock=crate::TEST_ENV_LOCK.lock().unwrap();
    let(root,_envs)=isolated();
    let walls=root.join("walls");
    let pic=png_at_path(&walls,"default.png");
    let d=daemon_at(&root,&walls);
    d.apply_default_wallpaper();
    assert_eq!(d.surface().snapshot().default.path,pic.display().to_string());
    assert_eq!(restore_outputs(&d),(1,1));
    let _=fs::remove_dir_all(root);
}
#[test]
fn settings_wallpaper_prefers_scheme_and_ignores_missing(){
    let _lock=crate::TEST_ENV_LOCK.lock().unwrap();
    let(root,envs)=isolated();
    let _non_headless=crate::TestEnv::set("ASURA_WALLPAPER_HEADLESS","");
    let dark=png_at_path(&root,"dark one.png");
    let light=png_at_path(&root,"light.jpg");
    let mut vals:HashMap<&str,String>=HashMap::new();
    vals.insert("color-scheme","'prefer-dark'".into());
    vals.insert("wallpaper-path",format!("'file://{}'",light.display()));
    vals.insert("wallpaper-path-dark",format!("'file://{}'",dark.parent().unwrap().join("dark%20one.png").display()));
    assert_eq!(settings_wallpaper_with(|_s,key|vals.get(key).cloned().unwrap_or_default()),dark.display().to_string());
    vals.insert("color-scheme","'default'".into());
    assert_eq!(settings_wallpaper_with(|_s,key|vals.get(key).cloned().unwrap_or_default()),light.display().to_string());
    vals.insert("wallpaper-path","''".into());
    vals.insert("wallpaper-path-dark","'file:///nonexistent.png'".into());
    assert_eq!(settings_wallpaper_with(|_s,key|vals.get(key).cloned().unwrap_or_default()),String::new());
    drop(envs);
    let _headless=crate::TestEnv::set("ASURA_WALLPAPER_HEADLESS","1");
    assert_eq!(settings_wallpaper(),String::new());
    let _=fs::remove_dir_all(root);
}
#[test]
fn set_audio_persists_and_updates_frame_without_bumping_revision(){
    let _lock=crate::TEST_ENV_LOCK.lock().unwrap();
    let(root,_envs)=isolated();
    let d=daemon_at(&root,&root.join("walls"));
    write_state(&d,&[("*","/tmp/p.png")]);
    d.surface().show("/tmp/p.png","Cover",Value::Null,false,true,"clip",true,50);
    let rev=d.surface().snapshot().default.revision;
    set_audio(&d,Some(false),Some(180),&[]);
    let state=d.outputs_state_raw();
    assert_eq!(state["*"]["mute"],json!(false));
    assert_eq!(state["*"]["volume"],json!(100));
    let frame=d.surface().snapshot();
    assert!(!frame.default.mute);
    assert_eq!(frame.default.volume,100);
    assert_eq!(frame.default.revision,rev);
    let _=fs::remove_dir_all(root);
}
#[test]
fn heal_animated_webp_reclassifies_stills_once(){
    let _lock=crate::TEST_ENV_LOCK.lock().unwrap();
    let(root,_envs)=isolated();
    let bin=root.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let ffprobe=bin.join("ffprobe");
    fs::write(&ffprobe,"#!/bin/sh\nlast=\"\"\nfor a in \"$@\"; do last=\"$a\"; done\ncase \"$last\" in *still*) printf '1\\n';; *) printf '12\\n';; esac\n").unwrap();
    #[cfg(unix)]{
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&ffprobe,fs::Permissions::from_mode(0o755)).unwrap();
    }
    let old_path=std::env::var("PATH").unwrap_or_default();
    let _path=crate::TestEnv::set("PATH",format!("{}:{old_path}",bin.display()));
    let wall=root.join("walls");
    fs::create_dir_all(&wall).unwrap();
    let still=wall.join("still.webp");
    let motion=wall.join("motion.webp");
    fs::write(&still,b"x").unwrap();
    fs::write(&motion,b"x").unwrap();
    let d=daemon_at(&root,&wall);
    {
        let mut s=d.store().inner.lock().unwrap();
        s.entries.insert("still.webp".into(),Entry{key:"still.webp".into(),name:"still.webp".into(),kind:"video".into(),video_file:"anim/still.mp4".into(),..Default::default()});
        s.entries.insert("motion.webp".into(),Entry{key:"motion.webp".into(),name:"motion.webp".into(),kind:"video".into(),video_file:"anim/motion.mp4".into(),..Default::default()});
    }
    let mut outputs:HashMap<String,Map<String,Value>>=HashMap::new();
    outputs.insert("*".into(),Map::from_iter([("type".into(),json!("video")),("path".into(),json!(still.display().to_string()))]));
    config::save_json(&d.config().cache_dir().join("outputs.json"),&outputs);
    d.heal_animated_webp();
    let still_entry=d.store().get("still.webp").unwrap();
    assert_eq!(still_entry.kind,"static");
    assert_eq!(still_entry.video_file,"");
    assert_eq!(d.store().get("motion.webp").unwrap().kind,"video");
    let out:HashMap<String,Map<String,Value>>=config::load_json(&d.config().cache_dir().join("outputs.json"));
    assert_eq!(out["*"]["type"],json!("static"));
    assert_eq!(d.store().state_get("webpHealRev").as_deref(),Some("1"));
    d.store().mutate("still.webp",|e|{e.kind="video".into();e.video_file="anim/still.mp4".into();});
    d.heal_animated_webp();
    let again=d.store().get("still.webp").unwrap();
    assert_eq!(again.kind,"video");
    assert_eq!(again.video_file,"anim/still.mp4");
    let _=fs::remove_dir_all(root);
}
}
