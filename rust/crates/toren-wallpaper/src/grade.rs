use serde_json::Value;
use std::fs;
use std::path::{Path,PathBuf};
use std::process::Command;
use std::sync::Mutex;

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]pub struct GradeParams{pub brightness:i64,pub contrast:i64,pub saturation:i64,pub warmth:i64,pub vignette:bool,pub negate:bool,pub size:i64}
pub struct Grader{cache:PathBuf,rev:Mutex<u64>}
impl Grader{
    pub fn new(cache:PathBuf)->Self{Self{cache,rev:Mutex::new(0)}}
    pub fn preview(&self,input:&Path,mut p:GradeParams)->Result<PathBuf,String>{if input.as_os_str().is_empty(){return Err("missing 'input' parameter".into());}p.size=1100;let slot={let mut n=self.rev.lock().unwrap();*n+=1;*n%2};let out=self.cache.join(format!("grade-preview-{slot}.png"));run_grade(input,&out,p).map_err(|e|format!("grade preview failed: {e}"))?;Ok(out)}
    pub fn commit(&self,input:&Path,output:Option<&Path>,mut p:GradeParams)->Result<PathBuf,String>{if input.as_os_str().is_empty(){return Err("missing 'input' parameter".into());}p.size=0;let out=match output{Some(p)=>p.to_path_buf(),None=>edited_path(input)?};run_grade(input,&out,p).map_err(|e|format!("grade commit failed: {e}"))?;Ok(out)}
}
pub fn params_from(v:&Value)->GradeParams{GradeParams{brightness:int(v,"brightness"),contrast:int(v,"contrast"),saturation:int(v,"saturation"),warmth:int(v,"warmth"),vignette:v.get("vignette").and_then(Value::as_bool).unwrap_or(false),negate:v.get("negate").and_then(Value::as_bool).unwrap_or(false),size:0}}
fn int(v:&Value,k:&str)->i64{v.get(k).and_then(Value::as_i64).or_else(||v.get(k).and_then(Value::as_f64).map(|n|n as i64)).unwrap_or(0)}
pub fn edited_path(input:&Path)->Result<PathBuf,String>{let name=input.file_name().and_then(|n|n.to_str()).ok_or_else(||format!("input has no stem: {}",input.display()))?;let p=Path::new(name);let stem=p.file_stem().and_then(|x|x.to_str()).filter(|x|!x.is_empty()).ok_or_else(||format!("input has no stem: {}",input.display()))?;let ext=p.extension().and_then(|x|x.to_str()).filter(|x|!x.is_empty()).unwrap_or("png");Ok(input.parent().unwrap_or(Path::new(".")).join(format!("{stem}.edit.{ext}")))}
pub fn build_grade_args(input:&Path,output:&Path,p:GradeParams)->Vec<String>{let mut a=vec![input.display().to_string()];if p.size>0{a.extend(["-resize".into(),format!("{}x{}>",p.size,p.size)]);}if p.warmth!=0{let r=1.+p.warmth as f64*0.0018;let b=1.-p.warmth as f64*0.0018;a.extend(["-channel".into(),"R".into(),"-evaluate".into(),"multiply".into(),format!("{r:.4}"),"+channel".into(),"-channel".into(),"B".into(),"-evaluate".into(),"multiply".into(),format!("{b:.4}"),"+channel".into()]);}a.extend(["-modulate".into(),format!("{}, {},100",100+p.brightness,100+p.saturation).replace(", ",",")]);if p.contrast!=0{a.extend(["-brightness-contrast".into(),format!("0x{}",p.contrast)]);}if p.vignette{a.extend(["-background".into(),"black".into(),"-vignette".into(),"0x18".into()]);}if p.negate{a.push("-negate".into());}a.push(output.display().to_string());a}
fn run_grade(input:&Path,output:&Path,p:GradeParams)->Result<(),String>{if let Some(parent)=output.parent(){fs::create_dir_all(parent).map_err(|e|e.to_string())?;}let args=build_grade_args(input,output,p);let out=Command::new("magick").args(&args).output().map_err(|e|e.to_string())?;if out.status.success(){Ok(())}else{Err(format!("magick failed: {}",String::from_utf8_lossy(&out.stderr).trim()))}}

#[cfg(test)]mod tests{
use super::*;
use std::time::{SystemTime,UNIX_EPOCH};
fn strs(v:&[&str])->Vec<String>{v.iter().map(|x|x.to_string()).collect()}
fn temp()->PathBuf{let d=std::env::temp_dir().join(format!("toren-grade-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&d).unwrap();d}
fn have_magick()->bool{Command::new("magick").arg("-version").output().map(|o|o.status.success()).unwrap_or(false)}
#[test]
fn build_args_match_magick_wire_order(){
    let cases:Vec<(GradeParams,Vec<&str>)>=vec![
        (GradeParams::default(),vec!["in.png","-modulate","100,100,100","out.png"]),
        (GradeParams{size:1100,..Default::default()},vec!["in.png","-resize","1100x1100>","-modulate","100,100,100","out.png"]),
        (GradeParams{brightness:10,saturation:-20,..Default::default()},vec!["in.png","-modulate","110,80,100","out.png"]),
        (GradeParams{contrast:-22,..Default::default()},vec!["in.png","-modulate","100,100,100","-brightness-contrast","0x-22","out.png"]),
        (GradeParams{warmth:46,..Default::default()},vec!["in.png","-channel","R","-evaluate","multiply","1.0828","+channel","-channel","B","-evaluate","multiply","0.9172","+channel","-modulate","100,100,100","out.png"]),
        (GradeParams{warmth:-44,..Default::default()},vec!["in.png","-channel","R","-evaluate","multiply","0.9208","+channel","-channel","B","-evaluate","multiply","1.0792","+channel","-modulate","100,100,100","out.png"]),
        (GradeParams{vignette:true,..Default::default()},vec!["in.png","-modulate","100,100,100","-background","black","-vignette","0x18","out.png"]),
        (GradeParams{vignette:true,negate:true,..Default::default()},vec!["in.png","-modulate","100,100,100","-background","black","-vignette","0x18","-negate","out.png"]),
        (GradeParams{brightness:-4,contrast:18,saturation:-8,warmth:12,vignette:true,size:1100,..Default::default()},vec!["in.png","-resize","1100x1100>","-channel","R","-evaluate","multiply","1.0216","+channel","-channel","B","-evaluate","multiply","0.9784","+channel","-modulate","96,92,100","-brightness-contrast","0x18","-background","black","-vignette","0x18","out.png"]),
    ];
    for (p,want) in cases{assert_eq!(build_grade_args(Path::new("in.png"),Path::new("out.png"),p),strs(&want),"{p:?}");}
}
#[test]
fn params_and_edited_path(){
    assert_eq!(params_from(&serde_json::json!({"brightness":12,"contrast":-7,"saturation":30,"warmth":-40,"vignette":true,"negate":true})),GradeParams{brightness:12,contrast:-7,saturation:30,warmth:-40,vignette:true,negate:true,size:0});
    assert_eq!(params_from(&serde_json::json!({})),GradeParams::default());
    assert_eq!(edited_path(Path::new("/pics/wall.jpg")).unwrap(),PathBuf::from("/pics/wall.edit.jpg"));
    assert_eq!(edited_path(Path::new("/pics/wall")).unwrap(),PathBuf::from("/pics/wall.edit.png"));
    assert!(edited_path(Path::new("/")).is_err());
}
#[test]
fn missing_inputs_are_rejected(){let g=Grader::new(std::env::temp_dir());assert!(g.preview(Path::new(""),GradeParams::default()).is_err());assert!(g.commit(Path::new(""),None,GradeParams::default()).is_err());}
#[test]
fn preview_and_commit_with_magick(){
    if !have_magick(){return;}
    let root=temp();
    let cache=root.join("cache");
    fs::create_dir_all(&cache).unwrap();
    let dir=root.join("dir");
    fs::create_dir_all(&dir).unwrap();
    let src=dir.join("wall.png");
    crate::image_codec::write_png(&crate::image_codec::RgbaImage::new(8,8),&src).unwrap();
    let g=Grader::new(cache.clone());
    let p=GradeParams{brightness:10,contrast:8,saturation:20,warmth:12,vignette:true,..Default::default()};
    let prev1=g.preview(&src,p).unwrap();
    assert_eq!(prev1.parent().unwrap(),cache);
    let name=prev1.file_name().unwrap().to_string_lossy();
    assert!(name.starts_with("grade-preview-")&&name.ends_with(".png"));
    assert!(fs::metadata(&prev1).unwrap().len()>0);
    let prev2=g.preview(&src,p).unwrap();
    assert_ne!(prev1,prev2);
    let out=g.commit(&src,None,p).unwrap();
    assert_eq!(out,dir.join("wall.edit.png"));
    assert!(fs::metadata(&out).unwrap().len()>0);
    assert!(fs::metadata(&src).unwrap().len()>0);
    let explicit=dir.join("chosen.png");
    let got=g.commit(&src,Some(&explicit),p).unwrap();
    assert_eq!(got,explicit);
    assert!(fs::metadata(&explicit).unwrap().len()>0);
    let _=fs::remove_dir_all(root);
}
}
