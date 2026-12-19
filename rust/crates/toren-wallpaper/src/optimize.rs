use serde_json::{json,Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path,PathBuf};
use std::process::Command;
use std::sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}};
use std::thread;

pub const KIND_OPTIMIZE:&str="optimize";pub const KIND_CONVERT:&str="convert";
#[derive(Clone,Debug,Default)]struct Job{running:bool,progress:usize,total:usize,current:String,succeeded:usize,skipped:usize,failed:usize,cancel:Option<Arc<AtomicBool>>}
#[derive(Clone)]pub struct Optimizer{wall:PathBuf,video:PathBuf,events:Option<Arc<dyn Fn(String,Value)+Send+Sync>>,jobs:Arc<Mutex<HashMap<String,Job>>>}
impl Optimizer{
 pub fn new(wall:PathBuf,video:PathBuf,events:Option<Arc<dyn Fn(String,Value)+Send+Sync>>)->Self{Self{wall,video,events,jobs:Arc::new(Mutex::new(HashMap::from([(KIND_OPTIMIZE.into(),Job::default()),(KIND_CONVERT.into(),Job::default())])))} }
 pub fn presets(&self,kind:&str)->Vec<Value>{["light","balanced","quality"].iter().map(|id|if kind==KIND_CONVERT{let(crf,maxrate,bufsize)=match *id{"light"=>(28,"6M","12M"),"balanced"=>(26,"10M","20M"),_=>(23,"16M","32M")};json!({"id":id,"label":label(id),"crf":crf,"maxrate":maxrate,"bufsize":bufsize})}else{json!({"id":id,"label":label(id),"quality":match *id{"light"=>82,"balanced"=>88,_=>94},"formats":["png","jpg","jpeg","gif"]})}).collect()}
 pub fn start(&self,kind:&str,preset:&str,res:&str)->Result<(),String>{let size=match res{"1080p"=>(1920,1080),"2k"=>(2560,1440),"4k"=>(3840,2160),_=>return Err(format!("unknown resolution: {res}"))};if kind!=KIND_OPTIMIZE&&kind!=KIND_CONVERT{return Err(format!("unknown kind: {kind}"));}if !["light","balanced","quality"].contains(&preset){return Err(format!("unknown preset: {preset}"));}let cancel=Arc::new(AtomicBool::new(false));{let mut jobs=self.jobs.lock().unwrap();let j=jobs.entry(kind.into()).or_default();if j.running{return Err("already running".into());}*j=Job{running:true,cancel:Some(cancel.clone()),..Default::default()};}let this=self.clone();let k=kind.to_string();let p=preset.to_string();thread::spawn(move||this.run(&k,&p,size,cancel));Ok(())}
 fn run(&self,kind:&str,preset:&str,res:(i32,i32),cancel:Arc<AtomicBool>){let dir=if kind==KIND_OPTIMIZE{&self.wall}else{&self.video};let exts:&[&str]=if kind==KIND_OPTIMIZE{&["png","jpg","jpeg","gif"]}else{&["mp4","webm","mkv","avi","mov"]};let files=scan_dir_by_ext(dir,exts);{let mut js=self.jobs.lock().unwrap();let j=js.entry(kind.into()).or_default();j.total=files.len();self.progress(kind,j);}
 for f in files{if cancel.load(Ordering::Relaxed){break;}let outcome=if kind==KIND_OPTIMIZE{optimize_one(&f,preset,res)}else{convert_one(&f,preset,res)};let mut jobs=self.jobs.lock().unwrap();let j=jobs.get_mut(kind).unwrap();j.current=f.file_name().unwrap_or_default().to_string_lossy().to_string();match outcome.as_str(){"ok"=>j.succeeded+=1,"skip"=>j.skipped+=1,_=>j.failed+=1}j.progress+=1;self.progress(kind,j);}
 let mut jobs=self.jobs.lock().unwrap();let j=jobs.get_mut(kind).unwrap();j.running=false;j.current.clear();let data=json!({if kind==KIND_OPTIMIZE{"optimized"}else{"converted"}:j.succeeded,"skipped":j.skipped,"failed":j.failed});self.emit(format!("toren-wallpaper.wall.{kind}.finished"),data);
 }
 pub fn cancel(&self,kind:&str){if let Some(c)=self.jobs.lock().unwrap().get(kind).and_then(|x|x.cancel.clone()){c.store(true,Ordering::Relaxed);}}
 pub fn status(&self,kind:&str)->Value{let jobs=self.jobs.lock().unwrap();let j=jobs.get(kind).cloned().unwrap_or_default();status(kind,&j)}
 fn progress(&self,kind:&str,j:&Job){let ev=if kind==KIND_OPTIMIZE{"toren-wallpaper.wall.optimize.progress"}else{"toren-wallpaper.wall.convert.progress"};self.emit(ev.into(),status(kind,j));}
 fn emit(&self,event:String,data:Value){if let Some(e)=&self.events{e(event,data)}}
}
fn label(s:&str)->&str{match s{"light"=>"Light","balanced"=>"Balanced",_=>"Quality"}}
fn status(kind:&str,j:&Job)->Value{json!({"running":j.running,"progress":j.progress,"total":j.total,"currentFile":j.current,if kind==KIND_CONVERT{"converted"}else{"optimized"}:j.succeeded,"skipped":j.skipped,"failed":j.failed})}
pub fn scan_dir_by_ext(dir:&Path,exts:&[&str])->Vec<PathBuf>{let Ok(rd)=fs::read_dir(dir)else{return vec![]};let mut v:Vec<_>=rd.flatten().map(|e|e.path()).filter(|p|p.is_file()&&exts.contains(&p.extension().and_then(|x|x.to_str()).unwrap_or("").to_lowercase().as_str())).collect();v.sort();v}
pub fn hash_prefix(s:&str)->String{let h=s.as_bytes().iter().fold(0u32,|h,b|h.wrapping_mul(31).wrapping_add(*b as u32));format!("{h:08x}")}
fn optimize_one(src:&Path,preset:&str,res:(i32,i32))->String{let ext=src.extension().and_then(|x|x.to_str()).unwrap_or("").to_lowercase();let stem=src.file_stem().and_then(|x|x.to_str()).unwrap_or("wall");let finalp=src.with_file_name(format!("{stem}.webp"));let tmp=src.with_file_name(format!("{stem}.tmp.webp"));let q=match preset{"light"=>82,"quality"=>94,_=>88};let cmd=if ext=="gif"{let vf=format!("scale=min({}\\,iw):min({}\\,ih):force_original_aspect_ratio=decrease",res.0,res.1);Command::new("ffmpeg").args(["-y","-i"]).arg(src).args(["-vf",&vf,"-c:v","libwebp_anim","-quality",&q.to_string(),"-loop","0","-an"]).arg(&tmp).status()}else{let vf=format!("{}x{}>",res.0,res.1);Command::new("magick").args(["-limit","memory","512MiB","-limit","map","1GiB"]).arg(src).args(["-resize",&vf,"-quality",&q.to_string()]).arg(&tmp).status()};if cmd.map(|x|x.success()).unwrap_or(false)&&fs::rename(&tmp,&finalp).is_ok(){let _=fs::remove_file(src);"ok".into()}else{let _=fs::remove_file(tmp);"fail".into()}}
fn convert_one(src:&Path,preset:&str,res:(i32,i32))->String{let stem=src.file_stem().and_then(|x|x.to_str()).unwrap_or("wall");let dst=src.with_file_name(format!("{stem}_{}.mp4",hash_prefix(&src.display().to_string())));let tmp=src.with_file_name(format!(".{}.part.mp4",dst.file_name().unwrap_or_default().to_string_lossy()));let(crf,maxrate,bufsize)=match preset{"light"=>(28,"6M","12M"),"quality"=>(23,"16M","32M"),_=>(26,"10M","20M")};let vf=format!("scale=min({}\\,iw):min({}\\,ih):force_original_aspect_ratio=decrease:force_divisible_by=2",res.0,res.1);let ok=Command::new("ffmpeg").args(["-y","-i"]).arg(src).args(["-c:v","libx265","-preset","medium","-crf",&crf.to_string(),"-maxrate",maxrate,"-bufsize",bufsize,"-vf",&vf,"-an","-movflags","+faststart","-tag:v","hvc1"]).arg(&tmp).status().map(|x|x.success()).unwrap_or(false);if ok&&fs::rename(tmp,dst).is_ok(){let _=fs::remove_file(src);"ok".into()}else{"fail".into()}}

#[cfg(test)]mod tests{
use super::*;
use std::sync::mpsc;
use std::time::{Duration,SystemTime,UNIX_EPOCH};
fn temp(label:&str)->PathBuf{let d=std::env::temp_dir().join(format!("toren-{label}-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&d).unwrap();d}
fn have_magick()->bool{Command::new("magick").arg("-version").output().map(|o|o.status.success()).unwrap_or(false)}
fn names(dir:&Path,ext:&str)->Vec<String>{let mut v:Vec<_>=fs::read_dir(dir).unwrap().flatten().map(|e|e.file_name().to_string_lossy().to_string()).filter(|n|n.to_lowercase().ends_with(ext)).collect();v.sort();v}
fn recorder()->(Arc<dyn Fn(String,Value)+Send+Sync>,Arc<Mutex<Vec<(String,Value)>>>,mpsc::Receiver<()>,mpsc::Receiver<()>){
    let events=Arc::new(Mutex::new(Vec::new()));
    let(done_tx,done_rx)=mpsc::channel();
    let(first_tx,first_rx)=mpsc::channel();
    let store=events.clone();
    let cb=move |event:String,data:Value|{
        if data.get("progress").and_then(Value::as_u64).map(|p|p>=1).unwrap_or(false){let _=first_tx.send(());}
        let finished=event.ends_with(".finished");
        store.lock().unwrap().push((event,data));
        if finished{let _=done_tx.send(());}
    };
    (Arc::new(cb),events,first_rx,done_rx)
}
#[test]
fn preset_tables_filter_and_validation(){
    let d=temp("opt");
    for n in ["a.png","b.JPG","c.jpeg","d.gif","e.webp","f.txt","g.mp4","h.MOV"]{fs::write(d.join(n),b"x").unwrap();}
    fs::create_dir_all(d.join("sub")).unwrap();
    fs::write(d.join("sub/nested.png"),b"x").unwrap();
    let o=Optimizer::new(d.clone(),d.clone(),None);
    let imgs=scan_dir_by_ext(&d,&["png","jpg","jpeg","gif"]);
    let got:Vec<_>=imgs.iter().map(|p|p.file_name().unwrap().to_string_lossy().to_string()).collect();
    assert_eq!(got,vec!["a.png","b.JPG","c.jpeg","d.gif"]);
    let vids=scan_dir_by_ext(&d,&["mp4","webm","mkv","avi","mov"]);
    let got:Vec<_>=vids.iter().map(|p|p.file_name().unwrap().to_string_lossy().to_string()).collect();
    assert_eq!(got,vec!["g.mp4","h.MOV"]);
    let ip=o.presets(KIND_OPTIMIZE);
    assert_eq!(ip.len(),3);
    for (i,(id,label,q)) in [("light","Light",82),("balanced","Balanced",88),("quality","Quality",94)].iter().enumerate(){
        assert_eq!(ip[i]["id"],*id);assert_eq!(ip[i]["label"],*label);assert_eq!(ip[i]["quality"],*q);assert_eq!(ip[i]["formats"].as_array().unwrap().len(),4);
    }
    let vp=o.presets(KIND_CONVERT);
    assert_eq!(vp.len(),3);
    for (i,(id,crf)) in [("light",28),("balanced",26),("quality",23)].iter().enumerate(){
        assert_eq!(vp[i]["id"],*id);assert_eq!(vp[i]["crf"],*crf);assert!(!vp[i]["maxrate"].as_str().unwrap().is_empty());assert!(!vp[i]["bufsize"].as_str().unwrap().is_empty());
    }
    assert!(o.start(KIND_OPTIMIZE,"nope","1080p").is_err());
    assert!(o.start(KIND_OPTIMIZE,"balanced","nope").is_err());
    {let mut j=o.jobs.lock().unwrap();j.get_mut(KIND_OPTIMIZE).unwrap().running=true;}
    assert!(o.start(KIND_OPTIMIZE,"balanced","1080p").is_err());
    let _=fs::remove_dir_all(d);
}
#[test]
fn optimize_run_converts_pngs_and_cancel_stops_early(){
    if !have_magick(){return;}
    let root=temp("opt-run");
    let wall=root.join("wall");
    let vid=root.join("vid");
    fs::create_dir_all(&wall).unwrap();
    fs::create_dir_all(&vid).unwrap();
    for n in ["a.png","b.png"]{crate::image_codec::write_png(&crate::image_codec::RgbaImage::new(4,4),&wall.join(n)).unwrap();}
    let(cb,events,first_rx,done_rx)=recorder();
    let _=first_rx;
    let o=Optimizer::new(wall.clone(),vid.clone(),Some(cb));
    o.start(KIND_OPTIMIZE,"balanced","1080p").unwrap();
    done_rx.recv_timeout(Duration::from_secs(60)).unwrap();
    assert_eq!(names(&wall,".webp").len(),2);
    assert_eq!(names(&wall,".png").len(),0);
    let ev=events.lock().unwrap();
    assert!(ev.len()>=2);
    assert_eq!(ev[0].0,"toren-wallpaper.wall.optimize.progress");
    assert_eq!(ev.last().unwrap().0,"toren-wallpaper.wall.optimize.finished");
    assert_eq!(ev.last().unwrap().1["optimized"],2);
    assert!(ev[..ev.len()-1].iter().all(|(e,_)|e!="toren-wallpaper.wall.optimize.finished"));
    drop(ev);
    // Cancel once the first file has been processed.
    for i in 0..8{let name=format!("{}.png",(b'a'+i)as char);crate::image_codec::write_png(&crate::image_codec::RgbaImage::new(4,4),&wall.join(name)).unwrap();}
    let(cb,events2,first_rx,done_rx)=recorder();
    let _=events2;
    let o=Optimizer::new(wall.clone(),vid,Some(cb));
    o.start(KIND_OPTIMIZE,"balanced","1080p").unwrap();
    first_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    o.cancel(KIND_OPTIMIZE);
    done_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    let st=o.status(KIND_OPTIMIZE);
    assert_eq!(st["running"],false);
    assert_eq!(st["total"],8);
    assert!(st["progress"].as_u64().unwrap()<8);
    let _=fs::remove_dir_all(root);
}
}
