use crate::{detect::{detect,Detection,ProviderHyprland}, hyprland, model::*, watch};
use crate::action::Action;
use std::{borrow::Cow,env, io::Read, path::PathBuf, process::{Command,Stdio}, sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}}, thread, time::{Duration,Instant}};
use std::os::unix::process::CommandExt;

#[derive(Clone,Copy,Debug,Eq,PartialEq)] pub enum WmErrorKind{NoProvider,Unsupported,Cancelled,TimedOut,Io,Invalid,Other}
#[derive(Clone,Debug,Eq,PartialEq)] pub struct WmError{pub kind:WmErrorKind,pub message:Cow<'static,str>}
impl std::fmt::Display for WmError{fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{f.write_str(&self.message)}} impl std::error::Error for WmError{}
impl WmError{pub(crate) fn new(kind:WmErrorKind,msg:impl Into<Cow<'static,str>>)->Self{Self{kind,message:msg.into()}}}
pub const ERR_NO_PROVIDER:WmErrorKind=WmErrorKind::NoProvider; pub const ERR_UNSUPPORTED:WmErrorKind=WmErrorKind::Unsupported;
#[allow(non_upper_case_globals)] pub const ErrNoProvider:WmError=WmError{kind:WmErrorKind::NoProvider,message:Cow::Borrowed("no window manager provider available")};
#[allow(non_upper_case_globals)] pub const ErrUnsupported:WmError=WmError{kind:WmErrorKind::Unsupported,message:Cow::Borrowed("window manager does not support this action")};
pub type WmResult<T>=Result<T,WmError>;

#[derive(Clone,Default)] pub struct CancelToken(Arc<AtomicBool>);
impl CancelToken{pub fn new()->Self{Self::default()} pub fn cancel(&self){self.0.store(true,Ordering::SeqCst)} pub fn is_cancelled(&self)->bool{self.0.load(Ordering::SeqCst)}}
#[derive(Clone)] pub struct Context{token:CancelToken,deadline:Option<Instant>}
impl Default for Context{fn default()->Self{Self{token:CancelToken::new(),deadline:None}}}
impl Context{pub fn background()->Self{Self::default()} pub fn with_token(token:CancelToken)->Self{Self{token,deadline:None}} pub fn with_timeout(timeout:Duration)->(Self,CancelToken){let token=CancelToken::new();(Self{token:token.clone(),deadline:Some(Instant::now()+timeout)},token)} pub fn check(&self)->WmResult<()>{if self.token.is_cancelled(){Err(WmError::new(WmErrorKind::Cancelled,"operation canceled"))}else if self.deadline.is_some_and(|d|Instant::now()>=d){Err(WmError::new(WmErrorKind::TimedOut,"deadline exceeded"))}else{Ok(())}} fn sleep_slice(&self){thread::sleep(Duration::from_millis(5));}}

enum Provider{Hyprland,Exec(String)}
pub struct Client{detection:Detection,provider:Option<Provider>,caps:Mutex<Option<Caps>>}
impl Client{
 pub fn open()->Self{let d=detect();let provider=provider_for(&d.name);Self{detection:d,provider,caps:Mutex::new(None)}}
 pub fn open_named(name:&str)->Self{Self{detection:Detection{name:name.into(),live:false,source:"explicit".into()},provider:provider_for(name),caps:Mutex::new(None)}}
 pub fn detection(&self)->&Detection{&self.detection}
 pub fn available(&self)->bool{match &self.provider{None=>false,Some(Provider::Hyprland)=>find_program("hyprctl").is_some(),Some(Provider::Exec(n))=>find_program(&format!("toren-wm-{n}")).is_some()}}
 pub fn caps(&self)->WmResult<Caps>{self.caps_context(&Context::background())}
 pub fn caps_context(&self,ctx:&Context)->WmResult<Caps>{let mut c=self.caps.lock().unwrap();if let Some(v)=&*c{return Ok(v.clone())}let Some(p)=&self.provider else{return Err(no_provider())};let value=match p{Provider::Hyprland=>hyprland::caps(ctx)?,Provider::Exec(n)=>{let out=run_provider(ctx,&format!("toren-wm-{n}"),&["caps".into()])?;serde_json::from_slice(&out).map_err(|e|WmError::new(WmErrorKind::Invalid,e.to_string()))?}};*c=Some(value.clone());Ok(value)}
 pub fn can(&self,want:Capability)->bool{self.can_context(want,&Context::background())}
 pub fn can_context(&self,want:Capability,ctx:&Context)->bool{self.caps_context(ctx).map(|c|c.has(want)).unwrap_or(false)}
 pub fn act(&self,a:Action,args:&[&str])->WmResult<()>{self.act_context(&Context::background(),a,args)}
 pub fn act_context(&self,ctx:&Context,a:Action,args:&[&str])->WmResult<()>{self.act_output_context(ctx,a,args).map(|_|())}
 pub fn act_output(&self,a:Action,args:&[&str])->WmResult<String>{self.act_output_context(&Context::background(),a,args)}
 pub fn act_output_context(&self,ctx:&Context,a:Action,args:&[&str])->WmResult<String>{let Some(p)=&self.provider else{return Err(no_provider())};if let Some(cap)=a.capability(){if !self.caps_context(ctx)?.has(cap){return Err(WmError::new(WmErrorKind::Unsupported,format!("{}: {a}",ErrUnsupported.message)))}}let out=match p{Provider::Hyprland=>hyprland::act(ctx,a,args)?,Provider::Exec(n)=>{let mut argv=vec!["act".to_owned(),a.0.to_owned()];argv.extend(args.iter().map(|x|x.to_string()));run_provider(ctx,&format!("toren-wm-{n}"),&argv)?}};Ok(String::from_utf8_lossy(&out).trim().to_owned())}
 pub fn state(&self)->WmResult<Snapshot>{self.state_context(&Context::background())}
 pub fn state_context(&self,ctx:&Context)->WmResult<Snapshot>{match self.provider.as_ref(){None=>Err(no_provider()),Some(Provider::Hyprland)=>hyprland::state(ctx),Some(Provider::Exec(n))=>{let out=run_provider(ctx,&format!("toren-wm-{n}"),&["state".into()])?;serde_json::from_slice(&out).map_err(|e|WmError::new(WmErrorKind::Invalid,format!("{n} state: {e}")))}}}
 pub fn watch<F>(&self,ctx:&Context,on_frame:F)->WmResult<()> where F:FnMut(Frame){self.watch_kinds(ctx,&[],on_frame)}
 pub fn watch_kinds<F>(&self,ctx:&Context,kinds:&[FrameKind],mut on_frame:F)->WmResult<()> where F:FnMut(Frame){match self.provider.as_ref(){None=>Err(no_provider()),Some(Provider::Hyprland)=>watch::watch(ctx,kinds,&mut on_frame),Some(Provider::Exec(n))=>{let mut a=vec!["watch".to_owned()];a.extend(kinds.iter().map(|k|k.as_str().to_owned()));watch_exec(ctx,&format!("toren-wm-{n}"),&a,&mut on_frame)}}}
}
fn provider_for(name:&str)->Option<Provider>{if name.is_empty(){None}else if name==ProviderHyprland{Some(Provider::Hyprland)}else{Some(Provider::Exec(name.into()))}}
fn no_provider()->WmError{ErrNoProvider.clone()}
fn find_program(name:&str)->Option<PathBuf>{let path=env::var_os("PATH")?;env::split_paths(&path).map(|p|p.join(name)).find(|p|p.is_file()&&is_executable(p))}
#[cfg(unix)]fn is_executable(p:&std::path::Path)->bool{use std::os::unix::fs::PermissionsExt;std::fs::metadata(p).map(|m|m.permissions().mode()&0o111!=0).unwrap_or(false)}
#[cfg(not(unix))]fn is_executable(p:&std::path::Path)->bool{p.is_file()}

fn configure_provider(cmd:&mut Command){
 cmd.process_group(0);
 #[cfg(target_os="linux")]
 unsafe{cmd.pre_exec(||{if prctl(1,15usize,0usize,0usize,0usize)==0{Ok(())}else{Err(std::io::Error::last_os_error())}});}
}
#[cfg(target_os="linux")]extern "C"{fn prctl(option:i32,...)->i32;}

pub(crate) fn run_provider(ctx:&Context,bin:&str,args:&[String])->WmResult<Vec<u8>>{ctx.check()?;let path=find_program(bin).unwrap_or_else(||PathBuf::from(bin));let mut cmd=Command::new(path);cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());configure_provider(&mut cmd);let mut child=cmd.spawn().map_err(|e|WmError::new(WmErrorKind::Io,format!("{bin} {}: {e}",args.join(" "))))?;let mut stdout=child.stdout.take().unwrap();let mut stderr=child.stderr.take().unwrap();let ot=thread::spawn(move||{let mut b=Vec::new();let _=stdout.read_to_end(&mut b);b});let et=thread::spawn(move||{let mut b=Vec::new();let _=stderr.read_to_end(&mut b);b});let status=loop{match child.try_wait(){Ok(Some(s))=>break s,Ok(None)=>{},Err(e)=>{kill_group(child.id() as i32);let _=child.wait();return Err(WmError::new(WmErrorKind::Io,e.to_string()))}}if let Err(e)=ctx.check(){kill_group(child.id() as i32);let _=child.wait();let _=ot.join();let _=et.join();return Err(e)}ctx.sleep_slice()};let out=ot.join().unwrap_or_default();let err=String::from_utf8_lossy(&et.join().unwrap_or_default()).trim().to_owned();if !status.success(){let kind=if let Some(d)=ctx.deadline{if Instant::now()>=d{WmErrorKind::TimedOut}else{WmErrorKind::Io}}else{WmErrorKind::Io};let mut message=format!("{bin} {}: {status}",args.join(" "));if !err.is_empty(){message.push_str(": ");message.push_str(&err)}Err(WmError::new(kind,message))}else{Ok(out)}}
extern "C"{fn kill(pid:i32,sig:i32)->i32;}
fn kill_group(pid:i32){unsafe{let _=kill(-pid,9);}}
fn watch_exec<F:FnMut(Frame)>(ctx:&Context,bin:&str,args:&[String],on:&mut F)->WmResult<()>{
 let path=find_program(bin).unwrap_or_else(||PathBuf::from(bin));let mut cmd=Command::new(path);cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::inherit());configure_provider(&mut cmd);let mut child=cmd.spawn().map_err(|e|WmError::new(WmErrorKind::Io,e.to_string()))?;let stdout=child.stdout.take().unwrap();let(tx,rx)=std::sync::mpsc::channel();let reader=thread::spawn(move||{use std::io::BufRead;for line in std::io::BufReader::new(stdout).lines(){if tx.send(line).is_err(){break}}});loop{if ctx.check().is_err(){kill_group(child.id() as i32);let _=child.wait();let _=reader.join();return Ok(())}match rx.recv_timeout(Duration::from_millis(15)){Ok(Ok(line))=>if let Ok(f)=serde_json::from_str::<Frame>(&line){on(f)},Ok(Err(e))=>{kill_group(child.id() as i32);let _=child.wait();let _=reader.join();return Err(WmError::new(WmErrorKind::Io,e.to_string()))},Err(std::sync::mpsc::RecvTimeoutError::Disconnected)=>{let status=child.wait().map_err(|e|WmError::new(WmErrorKind::Io,e.to_string()))?;let _=reader.join();if status.success(){return Ok(())}return Err(WmError::new(WmErrorKind::Io,format!("{bin} watch exited {status}")))},Err(std::sync::mpsc::RecvTimeoutError::Timeout)=>{if let Some(status)=child.try_wait().map_err(|e|WmError::new(WmErrorKind::Io,e.to_string()))?{let _=reader.join();if status.success(){return Ok(())}return Err(WmError::new(WmErrorKind::Io,format!("{bin} watch exited {status}")))}}}}
}

#[cfg(test)]mod tests {
 use super::*;
 use std::{fs,os::unix::fs::PermissionsExt,sync::MutexGuard,time::{SystemTime,UNIX_EPOCH}};
 struct Guard{_lock:MutexGuard<'static,()>,path:Option<std::ffi::OsString>,cwd:PathBuf}
 impl Guard{fn path_with(&self,d:&std::path::Path){env::set_var("PATH",format!("{}:/usr/bin:/bin",d.display()));}}
 impl Drop for Guard{fn drop(&mut self){let _=env::set_current_dir(&self.cwd);if let Some(p)=self.path.take(){env::set_var("PATH",p)}else{env::remove_var("PATH")}}}
 fn guard()->Guard{Guard{_lock:crate::TEST_LOCK.lock().unwrap_or_else(|e|e.into_inner()),path:env::var_os("PATH"),cwd:env::current_dir().unwrap()}}
 fn temp()->PathBuf{let n=SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();let p=env::temp_dir().join(format!("toren-wm-test-{}-{n}",std::process::id()));fs::create_dir_all(&p).unwrap();p}
 fn script(path:&std::path::Path,s:&str){fs::write(path,s).unwrap();let mut p=fs::metadata(path).unwrap().permissions();p.set_mode(0o755);fs::set_permissions(path,p).unwrap();}
 #[test]fn empty_provider_name_returns_no_provider(){let _g=guard();assert_eq!(Client::open_named("").caps().unwrap_err().kind,WmErrorKind::NoProvider);}
 #[test]fn caps_reprobes_after_transient_failure(){let g=guard();let d=temp();let count=d.join("count");let bin=d.join("toren-wm-testwm");let sh=format!("#!/bin/sh\nn=$(cat '{}' 2>/dev/null || echo 0); echo $((n+1)) > '{}'; [ \"$1\" = caps ] || exit 0; [ \"$n\" != 0 ] || {{ echo starting >&2; exit 1; }}; printf '%s' '{{\"name\":\"testwm\",\"supports\":[\"nightLight\"],\"nightLightProcess\":\"gammastep\"}}'\n",count.display(),count.display());script(&bin,&sh);g.path_with(&d);let c=Client::open_named("testwm");assert!(c.caps().is_err());let caps=c.caps().unwrap();assert_eq!(caps.night_light_process,"gammastep");assert!(c.can(CAP_NIGHT_LIGHT));let _=fs::remove_dir_all(d);}
 #[test]fn act_propagates_caps_failure_without_marking_unsupported(){let g=guard();let d=temp();script(&d.join("toren-wm-testwm"),"#!/bin/sh\necho provider retraining >&2; exit 1\n");g.path_with(&d);let e=Client::open_named("testwm").act_context(&Context::background(),crate::ACTION_OUTPUT_POWER,&["on"]).unwrap_err();assert_ne!(e.kind,WmErrorKind::Unsupported);let _=fs::remove_dir_all(d);}
 #[test]fn timeout_kills_provider_process_group(){let g=guard();let d=temp();let childfile=d.join("child.pid");let sh=format!("#!/bin/sh\nif [ \"$1\" = caps ]; then printf '{{\"name\":\"testwm\",\"supports\":[\"outputPower\"]}}'; exit 0; fi\nsleep 30 & echo $! > '{}'; wait\n",childfile.display());script(&d.join("toren-wm-testwm"),&sh);g.path_with(&d);env::set_current_dir(&d).unwrap();let(ctx,token)=Context::with_timeout(Duration::from_millis(120));let e=Client::open_named("testwm").act_output_context(&ctx,crate::ACTION_OUTPUT_POWER,&["on"]).unwrap_err();assert!(matches!(e.kind,WmErrorKind::TimedOut|WmErrorKind::Cancelled));token.cancel();let pid=fs::read_to_string(&childfile).unwrap().trim().parse::<i32>().unwrap();let deadline=Instant::now()+Duration::from_secs(3);loop{let stat=fs::read_to_string(format!("/proc/{pid}/stat"));match stat{Err(e)if e.kind()==std::io::ErrorKind::NotFound=>break,Ok(s)if s.split_whitespace().nth(2)==Some("Z")=>break,_=>{assert!(Instant::now()<deadline,"provider child {pid} survived cancellation");thread::sleep(Duration::from_millis(20));}}}let _=fs::remove_dir_all(d);}
}
