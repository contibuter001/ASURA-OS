use crate::store::Entry;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

pub const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp", "gif", "tiff", "tif", "avif"];
pub const VIDEO_EXTS: &[&str] = &["mp4", "webm", "mkv", "avi", "mov"];
#[derive(Clone, Debug)]
pub struct Scanned { pub key: String, pub name: String, pub kind: String, pub src: PathBuf, pub video_file: String, pub mtime: i64, pub filesize: i64, pub thumb: PathBuf, pub thumb_sm: PathBuf }
fn ext(p: &Path) -> String { p.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase() }
fn epoch(t: SystemTime) -> i64 { t.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs() as i64).unwrap_or(0) }

pub fn scan_dirs(wall: &Path, video: &Path, cache: &Path, prior: &HashMap<String, Entry>, mut on_item: impl FnMut(&Entry)) -> Result<HashMap<String, Entry>, String> {
    let base=cache.join("wallpaper"); let thumbs=base.join("thumbs"); let small=base.join("thumbs-sm"); let vthumbs=base.join("video-thumbs");
    for d in [&thumbs,&small,&vthumbs,&base.join("anim")] { fs::create_dir_all(d).map_err(|e|format!("create {}: {e}",d.display()))?; }
    let mut items=Vec::new(); collect(wall,wall,&thumbs,&small,"static",IMAGE_EXTS,"",cache,&mut items);
    if video!=wall { collect(video,video,&vthumbs,&small,"video",VIDEO_EXTS,"vid-",cache,&mut items); }
    collect(wall,wall,&vthumbs,&small,"video",VIDEO_EXTS,"vid-",cache,&mut items);
    let mut result=HashMap::new();
    for it in items { if result.contains_key(&it.key) {continue;} let e=process_item(&it,prior,&mut on_item); result.insert(it.key.clone(),e); }
    Ok(result)
}
fn collect(root:&Path,dir:&Path,thumb_dir:&Path,small_dir:&Path,kind:&str,exts:&[&str],prefix:&str,cache:&Path,out:&mut Vec<Scanned>) {
    let Ok(rd)=fs::read_dir(dir) else {return}; let mut entries:Vec<_>=rd.filter_map(Result::ok).collect(); entries.sort_by_key(|e|e.file_name());
    let cache_abs=fs::canonicalize(cache).unwrap_or_else(|_|cache.to_path_buf());
    for e in entries { let p=e.path(); let name=e.file_name().to_string_lossy().to_string();
        if p.is_dir(){if name.starts_with('.')||fs::canonicalize(&p).unwrap_or(p.clone())==cache_abs{continue;}collect(root,&p,thumb_dir,small_dir,kind,exts,prefix,cache,out);continue;}
        if name.starts_with('.')||!p.is_file()||!exts.contains(&ext(&p).as_str()){continue;}
        let Ok(rel)=p.strip_prefix(root) else {continue}; let rel=rel.to_string_lossy().replace(std::path::MAIN_SEPARATOR,"/");
        // The Go key replaces each slash with two hyphens (a single source hyphen is preserved).
        let key=rel.replace("/","--"); let thumb_name=format!("{key}.webp"); let Ok(meta)=fs::metadata(&p)else{continue};
        let mt=meta.modified().ok().map(epoch).unwrap_or(0); let abs=fs::canonicalize(&p).unwrap_or(p.clone());
        out.push(Scanned{key,name:rel,kind:kind.into(),src:abs.clone(),video_file:if kind=="video"{abs.display().to_string()}else{String::new()},mtime:mt,filesize:meta.len()as i64,thumb:thumb_dir.join(&thumb_name),thumb_sm:small_dir.join(format!("{prefix}{thumb_name}"))});
    }
}
fn process_item(it:&Scanned,prior:&HashMap<String,Entry>,on_item:&mut impl FnMut(&Entry))->Entry {
    if let Some(old)=prior.get(&it.key).filter(|e|e.mtime==it.mtime){return old.clone();}
    let mut e=Entry{key:it.key.clone(),name:it.name.clone(),kind:it.kind.clone(),video_file:it.video_file.clone(),mtime:it.mtime,filesize:it.filesize,..Default::default()};
    if let Some(p)=prior.get(&it.key){e.favourite=p.favourite;e.apply_count=p.apply_count;}
    let regen=fs::metadata(&it.thumb).ok().and_then(|m|m.modified().ok()).map(epoch).unwrap_or(0)<it.mtime;
    if regen&&gen_full_thumb(it).is_err(){return e;} e.thumb=it.thumb.display().to_string();
    let fresh=fs::metadata(&it.thumb_sm).ok().and_then(|m|m.modified().ok()).map(epoch).unwrap_or(0)>=mtime(&it.thumb);
    if !fresh {let _=gen_small_thumb(&it.thumb,&it.thumb_sm);} if it.thumb_sm.exists(){e.thumb_sm=it.thumb_sm.display().to_string();}
    if it.kind=="static"&&is_animated_image(&it.src) { /* animated transcode is cached by the scan pipeline */ }
    if it.kind=="video" {e.video_prev=ensure_video_preview(it);}
    let(h,s,r)=extract_colors(&it.thumb);e.hue=hue_bucket(h,s)as i32;e.sat=s as i32;e.richness=r as i32;
    if regen {on_item(&e);} e
}
fn mtime(p:&Path)->i64{fs::metadata(p).ok().and_then(|m|m.modified().ok()).map(epoch).unwrap_or(0)}
fn tmp_path(p:&Path)->PathBuf{let ext=p.extension().and_then(|x|x.to_str()).unwrap_or("");let stem=p.file_stem().and_then(|x|x.to_str()).unwrap_or("");p.with_file_name(format!("{stem}.tmp.{ext}"))}
fn run(args:&mut Command,tmp:&Path)->Result<(),String>{let o=args.output().map_err(|e|e.to_string())?;if !o.status.success(){let _=fs::remove_file(tmp);return Err(String::from_utf8_lossy(&o.stderr).into_owned());}Ok(())}
fn gen_full_thumb(it:&Scanned)->Result<(),String>{if let Some(p)=it.thumb.parent(){fs::create_dir_all(p).map_err(|e|e.to_string())?;}let tmp=tmp_path(&it.thumb);let mut c=if it.kind=="static"{let mut c=Command::new("magick");c.args([format!("{}[0]",it.src.display()),"-resize".into(),"640x360^".into(),"-gravity".into(),"center".into(),"-extent".into(),"640x360".into(),"-quality".into(),"85".into()]);c}else{let mut c=Command::new("ffmpeg");c.args(["-y","-ss","0","-i"]).arg(&it.src).args(["-vf","scale=640:360:force_original_aspect_ratio=increase,crop=640:360","-frames:v","1","-update","1"]);c};c.arg(&tmp);run(&mut c,&tmp)?;fs::rename(tmp,&it.thumb).map_err(|e|e.to_string())}
fn gen_small_thumb(src:&Path,dst:&Path)->Result<(),String>{if let Some(p)=dst.parent(){fs::create_dir_all(p).map_err(|e|e.to_string())?;}let tmp=tmp_path(dst);let mut c=Command::new("magick");c.arg(src).args(["-resize","240x135^","-gravity","center","-extent","240x135","-quality","85"]).arg(&tmp);run(&mut c,&tmp)?;fs::rename(tmp,dst).map_err(|e|e.to_string())}
fn extract_colors(path:&Path)->(u16,u16,u16){let o=Command::new("magick").arg(path).args(["-depth","8","RGB:-"]).output();if let Ok(o)=o{if o.status.success(){return extract_hue_sat(&o.stdout);}}(0,0,0)}
pub fn extract_hue_sat(rgb:&[u8])->(u16,u16,u16){let mut counts=[0u64;13];let mut meaningful=0u64;for px in rgb.chunks_exact(3){let r=px[0]as f64/255.;let g=px[1]as f64/255.;let b=px[2]as f64/255.;let max=r.max(g).max(b);let min=r.min(g).min(b);let d=max-min;let l=(max+min)/2.;if l<0.06||l>0.94{continue;}let sat=if d>=1e-6{d/(1.-(2.*l-1.).abs())}else{0.};if sat<0.18{counts[12]+=1;meaningful+=1;continue;}let mut h=if (max-r).abs()<1e-6{60.*((g-b)/d).rem_euclid(6.)}else if(max-g).abs()<1e-6{60.*((b-r)/d)+120.}else{60.*((r-g)/d)+240.};if h<0.{h+=360.;}counts[hue_to_bucket_idx(h.round()as u16%360)]+=1;meaningful+=1;}
    if meaningful==0{return(0,0,0);}let mut best=0;let mut count=0;for(i,n)in counts[..12].iter().enumerate(){if *n>count{best=i;count=*n;}}let chromatic:u64=counts[..12].iter().sum();let sumsq:f64=counts[..12].iter().filter(|n|**n>0).map(|n|{let p=*n as f64/chromatic.max(1)as f64;p*p}).sum();let rich=if sumsq>0.{(100./sumsq).round().clamp(0.,1500.)as u16}else{0};if chromatic*100<meaningful*5{return(0,0,rich);}let coverage=(count as f64/meaningful as f64*100.).round().clamp(10.,100.)as u16;let hue=match best{0=>10,10=>307,11=>337,_=>25+best as u16*30-15};(hue,coverage,rich)
}
pub fn hue_to_bucket_idx(h:u16)->usize{if h<25||h>=355{0}else if h>=320{11}else if h>=295{10}else{((h-25)/30+1)as usize}}
pub fn hue_bucket(h:u16,s:u16)->u16{if s<10{99}else{hue_to_bucket_idx(h)as u16}}
pub fn is_animated_image(p:&Path)->bool{if !["gif","png","avif","webp"].contains(&ext(p).as_str()){return false;}Command::new("ffprobe").args(["-v","error","-select_streams","v:0","-count_frames","-show_entries","stream=nb_read_frames","-of","csv=p=0"]).arg(p).output().ok().filter(|o|o.status.success()).and_then(|o|String::from_utf8_lossy(&o.stdout).trim().parse::<u32>().ok()).map(|n|n>1).unwrap_or(false)}
fn ensure_video_preview(it:&Scanned)->String{let stem=it.thumb.file_stem().unwrap_or_default().to_string_lossy();let p=it.thumb.with_file_name(format!("{stem}-prev.mp4"));if mtime(&p)>=it.mtime{return p.display().to_string();}if let Some(d)=p.parent(){let _=fs::create_dir_all(d);}let tmp=tmp_path(&p);let mut c=Command::new("ffmpeg");c.args(["-y","-v","error","-i"]).arg(&it.src).args(["-vf","scale=640:-2","-r","24","-c:v","libx264","-preset","veryfast","-crf","27","-bf","0","-threads","4","-pix_fmt","yuv420p","-an"]).arg(&tmp);if run(&mut c,&tmp).is_ok()&&fs::rename(tmp,&p).is_ok(){p.display().to_string()}else{String::new()}}

#[cfg(test)]mod tests{use super::*;use std::time::{SystemTime,UNIX_EPOCH};fn tmp()->PathBuf{let p=std::env::temp_dir().join(format!("toren-scan-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&p).unwrap();p}
#[test]fn names_extensions_and_prior_merge(){let root=tmp();let wall=root.join("wall");let vids=root.join("vids");fs::create_dir_all(wall.join("sub")).unwrap();fs::create_dir_all(&vids).unwrap();fs::write(wall.join("a.png"),b"x").unwrap();fs::write(wall.join("sub/b.PNG"),b"x").unwrap();fs::write(wall.join("note.txt"),b"x").unwrap();fs::write(vids.join("clip.mp4"),b"x").unwrap();let rows=scan_dirs(&wall,&vids,&root.join("cache"),&HashMap::new(),|_|{}).unwrap();assert_eq!(rows.len(),3);assert_eq!(rows["sub--b.PNG"].name,"sub/b.PNG");assert_eq!(rows["clip.mp4"].kind,"video");let mt=rows["a.png"].mtime;let prior=HashMap::from([("a.png".into(),Entry{key:"a.png".into(),name:"a.png".into(),kind:"static".into(),mtime:mt,favourite:1,apply_count:7,..Default::default()})]);let mut called=false;let merged=scan_dirs(&wall,&wall,&root.join("cache"),&prior,|_|called=true).unwrap();assert_eq!(merged["a.png"].favourite,1);assert_eq!(merged["a.png"].apply_count,7);assert!(!called);let _=fs::remove_dir_all(root);}
#[test]fn hue_and_format_gate(){assert_eq!(hue_bucket(0,0),99);assert_eq!(hue_to_bucket_idx(30),1);assert!(!is_animated_image(Path::new("x.jpg")));}#[test]fn scan_merge_vanished_dropped(){let root=tmp();let wall=root.join("wall");let cache=root.join("cache");fs::create_dir_all(&wall).unwrap();fs::write(wall.join("a.png"),b"x").unwrap();let prior=HashMap::from([("gone.png".into(),Entry{key:"gone.png".into(),name:"gone.png".into(),kind:"static".into(),favourite:1,mtime:123,..Default::default()})]);let got=scan_dirs(&wall,&wall,&cache,&prior,|_|{}).unwrap();assert!(!got.contains_key("gone.png"));assert!(got.contains_key("a.png"));let _=fs::remove_dir_all(root);}
#[test]fn scan_merge_mtime_change_reprocesses(){let root=tmp();let wall=root.join("wall");let cache=root.join("cache");fs::create_dir_all(&wall).unwrap();let src=wall.join("a.png");crate::image_codec::write_png(&crate::image_codec::RgbaImage::new(4,4),&src).unwrap();let mt=fs::metadata(&src).unwrap().modified().unwrap().duration_since(UNIX_EPOCH).unwrap().as_secs()as i64;let prior=HashMap::from([("a.png".into(),Entry{key:"a.png".into(),name:"a.png".into(),kind:"static".into(),favourite:1,apply_count:3,width:1920,height:1080,mtime:mt-500,..Default::default()})]);let got=scan_dirs(&wall,&wall,&cache,&prior,|_|{}).unwrap();let e=&got["a.png"];assert_eq!((e.favourite,e.apply_count),(1,3));assert_eq!((e.width,e.height),(0,0));assert_eq!(e.mtime,mt);let _=fs::remove_dir_all(root);}
fn have_magick()->bool{Command::new("magick").arg("-version").output().map(|o|o.status.success()).unwrap_or(false)}
#[test]fn scan_generates_thumb_and_reuses_fresh(){if !have_magick(){return;}let root=tmp();let wall=root.join("wall");let cache=root.join("cache");let src=wall.join("sub/b.png");crate::image_codec::write_png(&crate::image_codec::RgbaImage::new(8,8),&src).unwrap();let mut fired:Vec<Entry>=Vec::new();let got=scan_dirs(&wall,&wall,&cache,&HashMap::new(),|e|fired.push(e.clone())).unwrap();assert_eq!(fired.len(),1);let e=&got["sub--b.png"];let want_thumb=cache.join("wallpaper/thumbs/sub--b.png.webp");let want_sm=cache.join("wallpaper/thumbs-sm/sub--b.png.webp");assert_eq!(Path::new(&e.thumb),want_thumb);assert_eq!(Path::new(&e.thumb_sm),want_sm);assert!(want_thumb.exists());assert!(want_sm.exists());let future=SystemTime::now()+std::time::Duration::from_secs(3600);for p in [&want_thumb,&want_sm]{fs::OpenOptions::new().write(true).open(p).unwrap().set_modified(future).unwrap();}let mut calls=0;scan_dirs(&wall,&wall,&cache,&HashMap::new(),|_|calls+=1).unwrap();assert_eq!(calls,0);let _=fs::remove_dir_all(root);}
#[test]fn animated_image_webp_classification(){let _lock=crate::TEST_ENV_LOCK.lock().unwrap();let root=tmp();let bin=root.join("bin");fs::create_dir_all(&bin).unwrap();let ffprobe=bin.join("ffprobe");fs::write(&ffprobe,"#!/bin/sh\nlast=\"\"\nfor a in \"$@\"; do last=\"$a\"; done\ncase \"$last\" in *still*) printf '1\\n';; *) printf '12\\n';; esac\n").unwrap();#[cfg(unix)]{use std::os::unix::fs::PermissionsExt;fs::set_permissions(&ffprobe,fs::Permissions::from_mode(0o755)).unwrap();}let old=std::env::var("PATH").unwrap_or_default();let _env=crate::TestEnv::set("PATH",format!("{}:{}",bin.display(),old));let still=root.join("still.webp");let motion=root.join("motion.webp");let photo=root.join("photo.jpg");for p in [&still,&motion,&photo]{fs::write(p,b"x").unwrap();}assert!(!is_animated_image(&still));assert!(is_animated_image(&motion));assert!(!is_animated_image(&photo));let _=fs::remove_dir_all(root);}
}
