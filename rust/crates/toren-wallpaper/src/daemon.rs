use crate::apply;
use crate::config::{self,Config};
use crate::effects;
use crate::grade::{GradeParams,Grader};
use crate::livewall_cache;
use crate::optimize::{Optimizer,KIND_CONVERT,KIND_OPTIMIZE};
use crate::playlist::PlaylistManager;
use crate::process::ManagedProcess;
use crate::proto::{self,Event,Request};
use crate::random::RandomRotation;
use crate::scan;
use crate::store::Store;
use crate::surface::WallSurface;
use crate::topics::EventHub;
use crate::transitions;
use crate::video::VideoPlayer;
use serde_json::{json,Map,Value};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead,BufReader,Write};
use std::os::unix::net::{UnixListener,UnixStream};
use std::path::{Path,PathBuf};
use std::sync::{Arc,Mutex,atomic::{AtomicBool,Ordering},mpsc};
use std::thread;
use std::time::Duration;

#[derive(Clone)]pub struct Daemon{pub(crate) inner:Arc<Inner>}
pub(crate) struct Inner{pub(crate) cfg:Mutex<Config>,pub(crate) surface:WallSurface,pub(crate) store:Store,pub(crate) events:EventHub,pub(crate) current:Mutex<String>,pub(crate) video:VideoPlayer,pub(crate) ui:ManagedProcess,pub(crate) random:Mutex<RandomRotation>,pub(crate) optimizer:Optimizer,pub(crate) grader:Grader,pub(crate) playlists:PlaylistManager,pub(crate) last_transition:Mutex<isize>,pub(crate) scanning:AtomicBool,pub(crate) restore_lock:Mutex<()>}
impl Daemon{
 pub fn new(cfg:Config)->Self{let cache=cfg.cache_dir();let store=Store::open(&cache);let events=EventHub::default();let ev=events.clone();let optimizer=Optimizer::new(cfg.wallpaper_dir(),cfg.video_dir(),Some(Arc::new(move|name,data|ev.publish(serde_json::to_string(&Event{event:name,data}).unwrap_or_default()))));let playlists=PlaylistManager::new(&cache,store.clone(),cfg.wallpaper_dir());Self{inner:Arc::new(Inner{cfg:Mutex::new(cfg.clone()),surface:WallSurface::default(),store,events,current:Mutex::new(String::new()),video:VideoPlayer::new(),ui:ManagedProcess::new(),random:Mutex::new(RandomRotation::default()),optimizer,grader:Grader::new(cache),playlists,last_transition:Mutex::new(-1),scanning:AtomicBool::new(false),restore_lock:Mutex::new(())})}}
 pub fn config(&self)->Config{self.inner.cfg.lock().unwrap().clone()}
 pub fn reload_config(&self){*self.inner.cfg.lock().unwrap()=config::load_config();}
 pub fn surface(&self)->&WallSurface{&self.inner.surface}
 pub fn store(&self)->&Store{&self.inner.store}
 pub fn broadcast(&self,name:&str,data:Value){let line=serde_json::to_string(&Event{event:name.into(),data}).unwrap_or_default();self.inner.events.publish(line)}
 pub fn current_name(&self)->String{self.inner.current.lock().unwrap().clone()}
 pub fn set_current(&self,s:&str){*self.inner.current.lock().unwrap()=s.into()}
 pub fn optimizer(&self)->&Optimizer{&self.inner.optimizer}
 pub fn playlists(&self)->&PlaylistManager{&self.inner.playlists}
 pub fn output_names(&self)->Vec<String>{let mut x:Vec<_>=self.outputs_state_raw().keys().cloned().collect();x.sort();x}
 pub fn rescan(&self,force:bool){if !force&&self.inner.scanning.swap(true,Ordering::SeqCst){return;}self.inner.scanning.store(true,Ordering::SeqCst);let c=self.config();let prior=self.inner.store.snapshot();let result=scan::scan_dirs(&c.wallpaper_dir(),&c.video_dir(),&c.cache_dir(),&prior,|e|self.broadcast("toren-wallpaper.wall.cached",serde_json::to_value(e).unwrap_or(Value::Null)));match result{Ok(x)=>{let n=x.len();self.inner.store.replace_all(x);self.broadcast("toren-wallpaper.wall.cache",json!({"status":"ready","count":n}));},Err(e)=>eprintln!("toren-wallpaper: scan: {e}")}self.inner.scanning.store(false,Ordering::SeqCst);}
 pub fn daemon_live(sock:&Path)->bool{UnixStream::connect(sock).is_ok()}
 pub fn run(&self)->std::io::Result<()> {let sock=config::socket_path();if let Some(p)=sock.parent(){fs::create_dir_all(p)?;}if Self::daemon_live(&sock){return Err(std::io::Error::new(std::io::ErrorKind::AddrInUse,format!("a daemon is already running on {}",sock.display())));}let _=fs::remove_file(&sock);let listener=UnixListener::bind(&sock)?;eprintln!("toren-wallpaper: listening on {}",sock.display());self.inner.surface.publish_current();if self.config().restore_enabled(){self.migrate_legacy_outputs();let(want,applied)=self.restore_outputs();if want==0{self.apply_default_wallpaper();}else if applied==0{let d=self.clone();thread::spawn(move||d.retry_restore());}}self.rescan(false);self.playlists().resume_all();self.broadcast("toren-wallpaper.wall.scan_done",json!({}));self.start_watchers();for conn in listener.incoming(){match conn{Ok(c)=>{let d=self.clone();thread::spawn(move||d.handle(c));},Err(e)=>return Err(e)}}Ok(())}
 fn start_watchers(&self){let d=self.clone();thread::spawn(move||{let mut last=fs::metadata(config::config_path()).and_then(|m|m.modified()).ok();loop{thread::sleep(Duration::from_secs(2));let now=fs::metadata(config::config_path()).and_then(|m|m.modified()).ok();if now.is_some()&&now!=last{last=now;d.reload_config();d.broadcast("toren-wallpaper.wall.config_changed",json!({}));}}});self.clone().watch_library();}
 fn handle(&self,mut conn:UnixStream){let _=conn.set_read_timeout(Some(Duration::from_millis(75)));let Ok(r)=conn.try_clone()else{return};let(tx,rx)=mpsc::channel::<Option<String>>();thread::spawn(move||{let mut br=BufReader::new(r);loop{let mut l=String::new();match br.read_line(&mut l){Ok(0)=>{let _=tx.send(None);break;},Ok(_)=>{let _=tx.send(Some(l));},Err(e)if e.kind()==std::io::ErrorKind::WouldBlock||e.kind()==std::io::ErrorKind::TimedOut=>continue,Err(_)=>{let _=tx.send(None);break;}}}});
    let first=match rx.recv(){Ok(Some(x))=>x.trim().to_string(),_=>return};if let Some(topic)=first.strip_prefix("subscribe "){if topic!="wallpaper"{let _=writeln!(conn,"err unknown topic: {topic}");return;}let(last,events)=self.inner.surface.topic.subscribe();if let Some(x)=last{let _=writeln!(conn,"{x}");}loop{match events.recv_timeout(Duration::from_millis(75)){Ok(x)=>if writeln!(conn,"{x}").is_err(){break},Err(mpsc::RecvTimeoutError::Disconnected)=>break,Err(mpsc::RecvTimeoutError::Timeout)=>if matches!(rx.try_recv(),Ok(None)){break}}}return;}
    let mut event_rx:Option<mpsc::Receiver<String>>=None;let mut current=Some(first);let mut closed=false;loop{let line=if let Some(l)=current.take(){Some(l)}else{match rx.recv_timeout(Duration::from_millis(40)){Ok(Some(x))=>Some(x),Ok(None)=>{closed=true;None},Err(mpsc::RecvTimeoutError::Timeout)=>None,Err(_)=>{closed=true;None}}};if let Some(l)=line.as_ref(){let cmd=l.trim();if !cmd.is_empty(){let reply=if cmd.starts_with('{'){self.dispatch_json(cmd,&mut event_rx)}else{self.dispatch_verb(cmd)};if writeln!(conn,"{reply}").is_err(){break;}}}if let Some(events)=&event_rx{if let Ok(ev)=events.try_recv(){if writeln!(conn,"{ev}").is_err(){break;}}}if closed{break;}}
 }
 fn dispatch_json(&self,line:&str,events:&mut Option<mpsc::Receiver<String>>)->String{let req:Request=match serde_json::from_str(line){Ok(x)=>x,Err(e)=>return format!("err parse: {e}")};if req.method=="subscribe"{if events.is_none(){*events=Some(self.inner.events.subscribe());}return serde_json::to_string(&proto::ok(req.id,json!({"subscribed":true}))).unwrap_or_default();}let r=self.dispatch_request(&req);serde_json::to_string(&r).unwrap_or_else(|e|format!("err serialize: {e}"))}
 pub fn dispatch_request(&self,req:&Request)->proto::Response{
    let p=proto::params(req);let id=req.id;let method=req.method.as_str();
    let result=match method{
      "status"=>Some(json!({"version":"0.2.0","current_wallpaper":if self.current_name().is_empty(){Value::Null}else{json!(self.current_name())}})),
      "wm.caps"=>Some(crate::compositor::caps()),"wm.focusedOutput"=>Some(json!({"name":self.handle_focused()})),
      "state.get"=>Some(json!({"value":self.inner.store.state_get(&proto::str_param(&p,"key","")).map(Value::String).unwrap_or(Value::Null)})),
      "state.set"=>{let key=proto::str_param(&p,"key","");if key.is_empty(){return proto::err(id,1,"missing 'key' parameter");}let v=p.get("value").and_then(Value::as_str).map(str::to_owned);self.inner.store.state_set(&key,v);Some(json!({"ok":true}))},
      "wall.list"=>{let rows=self.inner.store.list(proto::bool_param(&p,"favourites",false));Some(json!({"count":rows.len(),"wallpapers":rows}))},
      "wall.apply"=>{let kind=proto::str_param(&p,"type","static");if kind!="static"&&kind!="video"{return proto::err(id,1,format!("unsupported type: {kind}"));}let outs=proto::strs_param(&p,"outputs");let mute=map_bool(p.get("outputs_audio").unwrap_or(&Value::Null));let volume=map_int(p.get("outputs_volume").unwrap_or(&Value::Null));match apply::apply_wallpaper(self,&kind,&proto::str_param(&p,"path",""),"set",&outs,&mute,&volume){Ok(())=>Some(json!({"applied":self.current_name()})),Err(e)=>return proto::err(id,4,e)}},
      "wall.restore"=>{let _=self.restore_outputs();Some(json!({"ok":true}))},"effects.list"=>Some(json!({"effects":effects::effects_list()})),
      "effects.preview"=>match effects::effects_preview(&self.config().cache_dir(),Path::new(&proto::str_param(&p,"input","")),&proto::str_param(&p,"effect",""),p.get("params").unwrap_or(&Value::Null)){Ok(x)=>Some(json!({"output":x})),Err(e)=>return proto::err(id,3,e)},
      "effects.commit"=>match effects::effects_commit(Path::new(&proto::str_param(&p,"preview","")),Path::new(&proto::str_param(&p,"input","")),&proto::str_param(&p,"effect",""),p.get("params").unwrap_or(&Value::Null)){Ok(x)=>{self.rescan(true);Some(json!({"output":x}))},Err(e)=>return proto::err(id,3,e)},
      "effects.discard"=>match effects::effects_discard(Path::new(&proto::str_param(&p,"preview",""))){Ok(())=>Some(json!({"ok":true})),Err(e)=>return proto::err(id,3,e)},
      "optimize.start"|"video_convert.start"=>{let k=if method.starts_with("video") {KIND_CONVERT}else{KIND_OPTIMIZE};if let Err(e)=self.optimizer().start(k,&proto::str_param(&p,"preset","balanced"),&proto::str_param(&p,"resolution","4k")){return proto::err(id,3,e);}Some(json!({"started":true}))},
      "optimize.cancel"|"video_convert.cancel"=>{self.optimizer().cancel(if method.starts_with("video"){KIND_CONVERT}else{KIND_OPTIMIZE});Some(json!({"cancelled":true}))},
      "optimize.status"|"video_convert.status"=>Some(self.optimizer().status(if method.starts_with("video"){KIND_CONVERT}else{KIND_OPTIMIZE})),
      "optimize.presets"|"video_convert.presets"=>Some(json!({"presets":self.optimizer().presets(if method.starts_with("video"){KIND_CONVERT}else{KIND_OPTIMIZE})})),
      "wall.set_favourite"=>{let key=proto::str_param(&p,"key","");let fav=proto::bool_param(&p,"favourite",false)as i32;if !self.inner.store.mutate(&key,|e|e.favourite=fav){return proto::err(id,2,format!("unknown wallpaper: {key}"));}Some(json!({"ok":true}))},
      "wall.update_metadata"=>{let key=proto::str_param(&p,"key","");let _=self.inner.store.mutate(&key,|e|{if let Some(v)=p.get("filesize").and_then(Value::as_i64).filter(|v|*v>0){e.filesize=v;}if let Some(v)=p.get("width").and_then(Value::as_i64).filter(|v|*v>0){e.width=v as i32;}if let Some(v)=p.get("height").and_then(Value::as_i64).filter(|v|*v>0){e.height=v as i32;}});Some(json!({"ok":true}))},
      "wall.delete"=>match self.delete_wallpaper(&proto::str_param(&p,"key","")){Ok(())=>Some(json!({"ok":true})),Err(e)=>return proto::err(id,2,e)},
      "wall.import"=>match self.import_wallpaper(Path::new(&proto::str_param(&p,"path",""))){Ok(())=>Some(json!({"ok":true})),Err(e)=>return proto::err(id,2,e)},
      "wall.outputs"=>Some(json!({"outputs":apply::outputs_state(self)})),"wall.set_audio"=>{let mute=p.get("mute").and_then(Value::as_bool);let volume=p.get("volume").and_then(Value::as_i64).or_else(||p.get("volume").and_then(Value::as_f64).map(|v|v as i64)).map(|v|v as i32);let outs=proto::strs_param(&p,"outputs");apply::set_audio(self,mute,volume,&outs);Some(json!({"ok":true}))},
      "wall.cache_rebuild"|"wall.recompute_colors"=>{self.rescan(true);Some(json!({"started":true}))},"wall.cache_reset"=>{self.reset_cache();Some(json!({"started":true}))},
      "wall.cache_status"=>Some(json!({"ready":true,"count":self.inner.store.list(false).len()})),"wall.clear_video_cache"=>{let(r,f)=livewall_cache::prune_livewall_cache(proto::int_param(&p,"days",0));Some(json!({"removed":r,"freed":f}))},
      "wall.toggle"|"wall.show"=>{let _=self.inner.ui.ensure();self.broadcast(if method=="wall.toggle"{"toren-wallpaper.wall.toggle"}else{"toren-wallpaper.wall.show"},json!({}));Some(if method=="wall.toggle"{json!({"toggled":true})}else{json!({"ok":true})})},"wall.hide"=>{self.broadcast("toren-wallpaper.wall.hide",json!({}));Some(json!({"ok":true}))},
      "wall.random_start"=>{self.inner.random.lock().unwrap().start(proto::int_param(&p,"interval",300),proto::strs_param(&p,"types"),proto::bool_param(&p,"favourites_only",false));Some(json!({"started":true}))},"wall.random_stop"=>{self.inner.random.lock().unwrap().stop();Some(json!({"stopped":true}))},"wall.random_status"=>Some(self.inner.random.lock().unwrap().status()),
      "wall.rotation_status"=>Some(json!({"active":self.inner.random.lock().unwrap().running||self.playlists().any_assigned()})),"wall.rotation_stop"=>{self.inner.random.lock().unwrap().stop();self.playlists().stop_all();Some(json!({"stopped":true}))},
      "wall.palette_frame"=>{if let Some(x)=p.get("frame").and_then(Value::as_f64){config::patch_config("videoFrame",json!(x.max(0.)));self.reload_config();let _=self.restore_outputs();Some(json!({"frame":x.max(0.)}))}else{Some(json!({"frame":self.config().video_frame()}))}},
      "playlist.list"|"pl.list"|"playlist.memberships"=>Some(self.playlists().snapshot(self.output_names())),
      "playlist.create"=>{let name=proto::str_param(&p,"name","");if name.is_empty(){return proto::err(id,1,"missing 'name' parameter");}Some(json!({"id":self.playlists().create(&name)}))},
      "playlist.update"=>if self.playlists().update(proto::int_param(&p,"id",0),&proto::str_param(&p,"field",""),&proto::str_param(&p,"value","")){Some(json!({"ok":true}))}else{return proto::err(id,2,"unknown playlist or field")},
      "playlist.delete"=>{self.playlists().delete(proto::int_param(&p,"id",0));Some(json!({"ok":true}))},
      "playlist.members"|"pl.contents"=>Some(json!({"members":self.playlists().members(proto::int_param(&p,"id",0))})),
      "playlist.add"=>if self.playlists().add_member(proto::int_param(&p,"id",0),&proto::str_param(&p,"key","")){Some(json!({"ok":true}))}else{return proto::err(id,2,"unknown playlist")},
      "playlist.remove"=>{self.playlists().remove_member(proto::int_param(&p,"id",0),&proto::str_param(&p,"key",""));Some(json!({"ok":true}))},"playlist.move"=>{self.playlists().move_member(proto::int_param(&p,"id",0),&proto::str_param(&p,"key",""),proto::int_param(&p,"delta",0));Some(json!({"ok":true}))},
      "playlist.assign"=>if self.playlists().assign(&proto::str_param(&p,"output",""),proto::int_param(&p,"id",0)){Some(json!({"ok":true}))}else{return proto::err(id,2,"unknown playlist")},
      "playlist.toggle"=>{self.playlists().toggle(&proto::str_param(&p,"output",""),proto::int_param(&p,"id",0));Some(json!({"ok":true}))},"playlist.stop"=>{self.playlists().stop(proto::int_param(&p,"id",0));Some(json!({"ok":true}))},"playlist.play_now"=>{self.playlists().play_now(proto::int_param(&p,"id",0));Some(json!({"ok":true}))},
      "grade.preview"=>{let pp=grade_params(&p);match self.inner.grader.preview(Path::new(&proto::str_param(&p,"input","")),pp){Ok(x)=>Some(json!({"output":x})),Err(e)=>return proto::err(id,3,e)}},
      "grade.commit"=>{let pp=grade_params(&p);let out=proto::str_param(&p,"output","");match self.inner.grader.commit(Path::new(&proto::str_param(&p,"input","")),if out.is_empty(){None}else{Some(Path::new(&out))},pp){Ok(x)=>Some(json!({"output":x})),Err(e)=>return proto::err(id,3,e)}},
      _=>return proto::err(id,-32601,format!("unknown method: {method}")),
    };proto::ok(id,result.unwrap_or(Value::Null))
 }
 pub fn dispatch_verb(&self,line:&str)->String{crate::verbs::dispatch(self,line)}
 pub fn outputs_state_raw(&self)->HashMap<String,Map<String,Value>>{config::load_json(&self.config().cache_dir().join("outputs.json"))}
 pub fn save_outputs_raw(&self,state:&HashMap<String,Map<String,Value>>){let c=self.config().cache_dir();let _=fs::create_dir_all(&c);config::save_json(&c.join("outputs.json"),state);apply::sync_wall_state(state);}
 pub fn outputs_state(&self)->Value{let state=self.outputs_state_raw();let mut out=Map::new();for(k,e)in state{let mut x=Map::new();for field in ["type","path"]{if let Some(v)=e.get(field){x.insert(field.into(),v.clone());}}x.insert("mute".into(),e.get("mute").cloned().unwrap_or(json!(true)));x.insert("volume".into(),e.get("volume").cloned().unwrap_or(json!(100)));out.insert(k,Value::Object(x));}Value::Object(out)}
 pub fn restore_outputs(&self)->(usize,usize){apply::restore_outputs(self)}
 pub fn default_wallpaper(&self)->PathBuf{apply::default_wallpaper(self)}
 pub fn apply_default_wallpaper(&self){apply::apply_default_wallpaper(self)}
 pub fn migrate_legacy_outputs(&self){apply::migrate_legacy_outputs(self)}
 pub fn delete_wallpaper(&self,key:&str)->Result<(),String>{let Some(e)=self.inner.store.remove(key)else{return Err(format!("unknown wallpaper: {key}"))};let src=if e.video_file.is_empty(){self.config().wallpaper_dir().join(&e.name)}else{PathBuf::from(e.video_file)};if let Err(x)=fs::remove_file(src){if x.kind()!=std::io::ErrorKind::NotFound{return Err(x.to_string());}}for p in [e.thumb,e.thumb_sm]{if !p.is_empty(){let _=fs::remove_file(p);}}self.broadcast("toren-wallpaper.wall.file_removed",json!({"name":e.name,"type":e.kind}));Ok(())}
 pub fn import_wallpaper(&self,src:&Path)->Result<(),String>{if !src.is_file(){return Err(format!("source not readable: {}",src.display()));}let dst=self.config().wallpaper_dir().join(src.file_name().unwrap_or_default());fs::copy(src,dst).map_err(|e|e.to_string())?;self.rescan(true);Ok(())}
 pub fn reset_cache(&self){let cache=self.config().cache_dir();for d in ["wallpaper/thumbs","wallpaper/thumbs-sm","wallpaper/video-thumbs","wallpaper/anim"]{let _=fs::remove_dir_all(cache.join(d));}let was=self.inner.video.playing();if was{self.inner.video.stop();}let _=livewall_cache::prune_livewall_cache(0);self.inner.store.replace_all(HashMap::new());self.broadcast("toren-wallpaper.wall.cache",json!({"status":"started","progress":0,"total":0}));if was{let _=self.restore_outputs();}self.rescan(true);}
 pub fn transition_for(&self,mode:&str)->Option<transitions::PickedTransition>{let mut l=self.inner.last_transition.lock().unwrap();transitions::transition_for(&mut l,mode)}
 fn handle_focused(&self)->String{crate::compositor::probe_outputs().into_iter().find(|o|o.focused).map(|o|o.name).unwrap_or_default()}
}
fn map_bool(v:&Value)->HashMap<String,bool>{v.as_object().map(|m|m.iter().filter_map(|(k,v)|v.as_bool().map(|x|(k.clone(),x))).collect()).unwrap_or_default()}
fn map_int(v:&Value)->HashMap<String,i32>{v.as_object().map(|m|m.iter().filter_map(|(k,v)|v.as_i64().map(|x|(k.clone(),x.clamp(0,100)as i32))).collect()).unwrap_or_default()}
fn grade_params(p:&Map<String,Value>)->GradeParams{let v=Value::Object(p.clone());crate::grade::params_from(&v)}

pub fn run_daemon()->std::io::Result<()>{let d=Daemon::new(config::load_config());d.run()}
#[cfg(test)]
pub fn daemon_live(sock:&Path)->bool{Daemon::daemon_live(sock)}
#[cfg(test)]mod tests{use super::*;#[test]fn stale_socket_is_not_live(){let p=std::env::temp_dir().join(format!("toren-stale-{}.sock",std::process::id()));let _=fs::remove_file(&p);fs::write(&p,b"").unwrap();assert!(!daemon_live(&p));let _=fs::remove_file(p);}#[test]fn core_methods_keep_json_shapes(){let mut c=Config::default();c.paths.cache=std::env::temp_dir().join(format!("toren-daemon-{}",std::process::id())).display().to_string();let d=Daemon::new(c);let r=d.dispatch_request(&Request{method:"status".into(),id:7,..Default::default()});assert_eq!(r.id,7);assert!(r.result.unwrap().get("version").is_some());let e=d.dispatch_request(&Request{method:"missing".into(),id:9,..Default::default()});assert_eq!(e.error.unwrap().code,-32601);}
#[test]
fn run_refuses_while_daemon_live(){
    let _lock=crate::TEST_ENV_LOCK.lock().unwrap();
    let root=std::env::temp_dir().join(format!("toren-daemon-live-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    let runtime=root.join("run");
    fs::create_dir_all(&runtime).unwrap();
    let _home=crate::TestEnv::set("HOME",&root);
    let _runtime=crate::TestEnv::set("XDG_RUNTIME_DIR",&runtime);
    let _config=crate::TestEnv::set("XDG_CONFIG_HOME",root.join("config"));
    let _cache=crate::TestEnv::set("XDG_CACHE_HOME",root.join("cache"));
    let _state=crate::TestEnv::set("XDG_STATE_HOME",root.join("state"));
    let _headless=crate::TestEnv::set("ASURA_WALLPAPER_HEADLESS","1");
    let sock=config::socket_path();
    let listener=UnixListener::bind(&sock).unwrap();
    let mut c=Config::default();
    c.paths.cache=root.join("cache").display().to_string();
    c.paths.wallpaper=root.join("walls").display().to_string();
    let d=Daemon::new(c);
    let err=d.run().unwrap_err();
    assert_eq!(err.kind(),std::io::ErrorKind::AddrInUse);
    assert!(sock.exists());
    drop(listener);
    let _=fs::remove_dir_all(root);
}
}
