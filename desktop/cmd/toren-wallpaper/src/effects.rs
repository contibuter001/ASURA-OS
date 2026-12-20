use crate::effects_themes::{theme_lookup,theme_names};
use crate::image_codec::{read_png,write_png,RgbaImage};
use serde_json::{json,Value};
use std::fs;
use std::path::{Path,PathBuf};
use std::time::{SystemTime,UNIX_EPOCH};

pub fn effects_list()->Vec<Value>{
    let theme_options:Vec<Value>=theme_names().iter().map(|n|json!({"mode":n,"label":n})).collect();
    vec![schema("theme","Theme recolor","Snap every pixel to its nearest colour in a built-in palette.","Colour",vec![json!({"id":"theme","label":"Theme","type":"dropdown","default":"Catppuccin","options":theme_options})]),
    schema("invert","Invert","Invert every colour channel.","Adjust",vec![]),schema("flip","Flip","Flip the image vertically.","Transform",vec![]),schema("mirror","Mirror","Mirror the image horizontally.","Transform",vec![]),schema("grayscale","Grayscale","Drop colour, keep luminance.","Adjust",vec![]),
    schema("brightness","Brightness","Multiply pixel luminance.","Adjust",vec![json!({"id":"factor","label":"Factor","type":"number","min":0.1,"max":10.0,"step":0.05,"decimals":2,"default":1.1})]),
    schema("contrast","Contrast","Stretch or compress the tonal range.","Adjust",vec![json!({"id":"mode","label":"Mode","type":"dropdown","default":"normal","options":[{"mode":"normal","label":"Normal"},{"mode":"sigmoid","label":"Sigmoid"}]}),json!({"id":"factor","label":"Factor","type":"number","min":-100.0,"max":100.0,"step":1.0,"decimals":1,"default":25.0})]),
    schema("saturation","Saturation","Boost or mute colour intensity.","Adjust",vec![json!({"id":"percentage","label":"Percentage","type":"integer","min":-100,"max":100,"step":1,"default":25})]),schema("gamma","Gamma","Adjust the gamma curve.","Adjust",vec![json!({"id":"gamma","label":"Gamma","type":"number","min":0.1,"max":5.0,"step":0.05,"decimals":2,"default":1.0})]),schema("pixelate","Pixelate","Reduce the image to large blocky pixels.","Stylize",vec![json!({"id":"scale","label":"Scale","type":"integer","min":2,"max":100,"step":1,"default":15})]),schema("border","Border","Draw a coloured frame around the image.","Transform",vec![json!({"id":"color","label":"Colour","type":"color","default":"#1a1a1a"}),json!({"id":"thickness","label":"Thickness","type":"integer","min":0,"max":500,"step":1,"default":30}),json!({"id":"radius","label":"Radius","type":"integer","min":0,"max":500,"step":1,"default":0})]),schema("round","Round corners","Round off the image corners.","Transform",vec![json!({"id":"radius","label":"Radius","type":"integer","min":1,"max":1000,"step":1,"default":60})])]
}
fn schema(id:&str,label:&str,description:&str,category:&str,params:Vec<Value>)->Value{json!({"id":id,"label":label,"description":description,"category":category,"params":params})}
fn param_str(p:&Value,k:&str,d:&str)->String{p.get(k).and_then(Value::as_str).unwrap_or(d).into()}
fn param_num(p:&Value,k:&str,d:f64)->f64{p.get(k).and_then(Value::as_f64).unwrap_or(d)}
fn param_int(p:&Value,k:&str,d:i64)->i64{p.get(k).and_then(Value::as_i64).or_else(||p.get(k).and_then(Value::as_f64).map(|v|v as i64)).unwrap_or(d)}
pub fn effect_suffix(effect:&str,params:&Value)->String{if effect=="theme"{format!("theme-{}",param_str(params,"theme","Catppuccin").to_lowercase().replace(' ',"-"))}else{effect.into()}}
fn stem_ext(path:&Path)->Result<(String,String),String>{let name=path.file_name().and_then(|s|s.to_str()).ok_or_else(||format!("input has no stem: {}",path.display()))?;let p=Path::new(name);let stem=p.file_stem().and_then(|s|s.to_str()).unwrap_or("");if stem.is_empty(){return Err(format!("input has no stem: {}",path.display()));}let ext=p.extension().and_then(|s|s.to_str()).filter(|s|!s.is_empty()).unwrap_or("png");Ok((stem.into(),ext.into()))}
pub fn preview_dir(cache:&Path)->PathBuf{cache.join("effects-preview")}
pub fn preview_path(cache:&Path,input:&Path,suffix:&str)->Result<PathBuf,String>{let(stem,ext)=stem_ext(input)?;let ms=SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();Ok(preview_dir(cache).join(format!("{ms}-{stem}-{suffix}.{ext}")))}
pub fn library_path(input:&Path,suffix:&str)->Result<PathBuf,String>{let(stem,ext)=stem_ext(input)?;Ok(input.parent().unwrap_or(Path::new(".")).join("effects").join(format!("{stem}-{suffix}.{ext}")))}
pub fn effects_preview(cache:&Path,input:&Path,effect:&str,params:&Value)->Result<PathBuf,String>{let suffix=effect_suffix(effect,params);let out=preview_path(cache,input,&suffix).map_err(|e|format!("path resolution failed: {e}"))?;render_to_file(effect,input,params,&out).map_err(|e|format!("{effect} failed: {e}"))?;Ok(out)}
pub fn effects_commit(preview:&Path,input:&Path,effect:&str,params:&Value)->Result<PathBuf,String>{let finalp=library_path(input,&effect_suffix(effect,params)).map_err(|e|format!("path resolution failed: {e}"))?;commit_preview(preview,&finalp).map_err(|e|format!("commit failed: {e}"))?;Ok(finalp)}
pub fn effects_discard(path:&Path)->Result<(),String>{match fs::remove_file(path){Ok(())=>Ok(()),Err(e)if e.kind()==std::io::ErrorKind::NotFound=>Ok(()),Err(e)=>Err(e.to_string())}}
fn commit_preview(preview:&Path,finalp:&Path)->Result<(),String>{if let Some(p)=finalp.parent(){fs::create_dir_all(p).map_err(|e|e.to_string())?;}if fs::rename(preview,finalp).is_ok(){return Ok(());}let staging=PathBuf::from(format!("{}.staging",finalp.display()));fs::copy(preview,&staging).map_err(|e|e.to_string())?;fs::rename(staging,finalp).map_err(|e|e.to_string())?;let _=fs::remove_file(preview);Ok(())}
fn render_to_file(effect:&str,input:&Path,params:&Value,output:&Path)->Result<(),String>{let mut image=read_png(input)?;image=render_effect(effect,image,params)?;if let Some(p)=output.parent(){fs::create_dir_all(p).map_err(|e|e.to_string())?;}let ext=output.extension().and_then(|s|s.to_str()).unwrap_or("").to_lowercase();if ext.is_empty()||ext=="png"{write_png(&image,output)}else{Err(format!("unsupported output image format: {ext}"))}}
pub fn render_effect(effect:&str,mut img:RgbaImage,p:&Value)->Result<RgbaImage,String>{match effect{
    "invert"=>{for px in img.pixels.chunks_exact_mut(4){for c in &mut px[..3]{*c=255-*c;}}},
    "grayscale"=>{for px in img.pixels.chunks_exact_mut(4){let l=(0.2126*px[0]as f64+0.7152*px[1]as f64+0.0722*px[2]as f64).clamp(0.,255.)as u8;px[..3].fill(l);}},
    "brightness"=>{let f=param_num(p,"factor",1.1);for px in img.pixels.chunks_exact_mut(4){for c in &mut px[..3]{*c=(*c as f64*f).clamp(0.,255.)as u8;}}},
    "gamma"=>{let gamma=param_num(p,"gamma",1.).max(0.001);for px in img.pixels.chunks_exact_mut(4){for c in &mut px[..3]{*c=(((*c as f64/255.).powf(1./gamma)*255.).clamp(0.,255.))as u8;}}},
    "contrast"=>{let mode=param_str(p,"mode","normal");let factor=param_num(p,"factor",25.);for px in img.pixels.chunks_exact_mut(4){for c in &mut px[..3]{let n=*c as f64;let v=if mode=="sigmoid"{let k=(factor/25.).clamp(-8.,8.);let lo=1./(1.+(-k).exp());let hi=1./(1.+k.exp());let s=1./(1.+(-k*((n/255.-0.5)*2.)).exp());(s-lo)/(hi-lo).abs().max(1e-6)*255.}else{(n-127.5)*((factor+100.)/100.).max(0.)+127.5};*c=v.clamp(0.,255.)as u8;}}},
    "saturation"=>{let f=1.+param_int(p,"percentage",25)as f64/100.;for px in img.pixels.chunks_exact_mut(4){let (r,g,b)=(px[0]as f64,px[1]as f64,px[2]as f64);let l=0.299*r+0.587*g+0.114*b;px[0]=(l+(r-l)*f).clamp(0.,255.)as u8;px[1]=(l+(g-l)*f).clamp(0.,255.)as u8;px[2]=(l+(b-l)*f).clamp(0.,255.)as u8;}},
    "flip"=>{let src=img.clone();for y in 0..img.height{let a=y*img.width*4;let b=(img.height-1-y)*img.width*4;img.pixels[b..b+img.width*4].copy_from_slice(&src.pixels[a..a+img.width*4]);}},
    "mirror"=>{let src=img.clone();for y in 0..img.height{for x in 0..img.width{let a=(y*img.width+x)*4;let b=(y*img.width+(img.width-1-x))*4;img.pixels[b..b+4].copy_from_slice(&src.pixels[a..a+4]);}}},
    "pixelate"=>{let n=param_int(p,"scale",15).max(2)as usize;let src=img.clone();for by in (0..img.height).step_by(n){for bx in (0..img.width).step_by(n){let(ex,ey)=((bx+n).min(img.width),(by+n).min(img.height));let mut sum=[0u64;4];let count=((ex-bx)*(ey-by))as u64;for y in by..ey{for x in bx..ex{let i=(y*img.width+x)*4;for c in 0..4{sum[c]+=src.pixels[i+c]as u64;}}}let avg=sum.map(|s|(s/count)as u8);for y in by..ey{for x in bx..ex{let i=(y*img.width+x)*4;img.pixels[i..i+4].copy_from_slice(&avg);}}}}},
    "border"=>{let t=param_int(p,"thickness",30).max(0)as usize;let mut rgb=parse_hex(&param_str(p,"color","#1a1a1a")).unwrap_or([26,26,26]);let(w,h)=(img.width,img.height);let mut out=RgbaImage::new(w+2*t,h+2*t);for px in out.pixels.chunks_exact_mut(4){px[..3].copy_from_slice(&rgb);px[3]=255;}for y in 0..h{let s=y*w*4;let d=((y+t)*(w+2*t)+t)*4;out.pixels[d..d+w*4].copy_from_slice(&img.pixels[s..s+w*4]);}if param_int(p,"radius",0)>0{round_mask(&mut out,param_int(p,"radius",0)as usize);}img=out;rgb=[0,0,0];let _=rgb;},
    "round"=>round_mask(&mut img,param_int(p,"radius",60).max(1)as usize),
    "theme"=>{let name=param_str(p,"theme","Catppuccin");let pal=theme_lookup(&name).ok_or_else(||format!("unknown theme: {name}"))?;if pal.is_empty(){return Err(format!("theme {name} has no colours"));}let lut=build_palette_lut(pal,50.);for px in img.pixels.chunks_exact_mut(4){let ix=((px[0]as usize>>3)<<10)|((px[1]as usize>>3)<<5)|(px[2]as usize>>3);px[..3].copy_from_slice(&lut[ix]);}},
    _=>return Err(format!("unknown effect: {effect}")),
}Ok(img)}
fn round_mask(img:&mut RgbaImage,r:usize){let(w,h)=(img.width,img.height);if r>=w/2||r>=h/2{return;}let rf=r as f64;for y in 0..h{for x in 0..w{let cx=if x<r{rf}else if x>=w-r{(w-r)as f64}else{continue};let cy=if y<r{rf}else if y>=h-r{(h-r)as f64}else{continue};let dx=x as f64+0.5-cx;let dy=y as f64+0.5-cy;let dist=(dx*dx+dy*dy).sqrt();let alpha=if dist<=rf-0.5{1.}else if dist>=rf+0.5{0.}else{rf+0.5-dist};if alpha<1.{img.pixels[(y*w+x)*4+3]=(img.pixels[(y*w+x)*4+3]as f64*alpha)as u8;}}}}
fn parse_hex(s:&str)->Option<[u8;3]>{let h=s.strip_prefix('#').unwrap_or(s);if h.len()!=6{return None;}Some([u8::from_str_radix(&h[..2],16).ok()?,u8::from_str_radix(&h[2..4],16).ok()?,u8::from_str_radix(&h[4..6],16).ok()?])}
pub fn build_palette_lut(pal:&[[u8;3]],sigma:f64)->Vec<[u8;3]>{let mut lut=vec![[0;3];32*32*32];let den_scale=2.*sigma*sigma;for idx in 0..lut.len(){let t=[((idx>>10)*8+4)as f64,(((idx>>5)&31)*8+4)as f64,((idx&31)*8+4)as f64];let mut sums=[0.;3];let mut den=0.;for c in pal{let d=(t[0]-c[0]as f64).powi(2)+(t[1]-c[1]as f64).powi(2)+(t[2]-c[2]as f64).powi(2);let w=(-d/den_scale).exp();for j in 0..3{sums[j]+=c[j]as f64*w;}den+=w;}for j in 0..3{lut[idx][j]=(sums[j]/den.max(1e-30)).clamp(0.,255.)as u8;}}lut}

#[cfg(test)]mod tests{
use super::*;use std::time::{SystemTime,UNIX_EPOCH};
fn temp()->PathBuf{let p=std::env::temp_dir().join(format!("toren-effects-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&p).unwrap();p}
fn sample()->RgbaImage{let mut i=RgbaImage::new(24,18);for y in 0..18{for x in 0..24{let p=(y*24+x)*4;i.pixels[p..p+4].copy_from_slice(&[(x*9)as u8,(y*11)as u8,((x+y)*5)as u8,255]);}}i}
#[test]fn list_shape(){let xs=effects_list();assert!(xs.len()>=10);for x in &xs{assert!(x["id"].as_str().is_some());assert!(x["label"].as_str().is_some());assert!(x["description"].as_str().is_some());assert!(x["category"].as_str().is_some());assert!(x["params"].is_array());for p in x["params"].as_array().unwrap(){assert!(p["id"].is_string(),"param id in {}",x["id"]);assert!(p["label"].is_string(),"param label in {}",x["id"]);assert!(p["type"].is_string(),"param type in {}",x["id"]);}}for id in ["theme","invert","grayscale","brightness","contrast","saturation"]{assert!(xs.iter().any(|x|x["id"]==id));}let theme=xs.iter().find(|x|x["id"]=="theme").unwrap();assert_eq!(theme["category"],"Colour");}
#[test]fn tone_effects_change_pixels(){for (name,p) in [("invert",json!({})),("grayscale",json!({})),("brightness",json!({"factor":1.5})),("contrast",json!({"mode":"normal","factor":60})),("saturation",json!({"percentage":-100})),("gamma",json!({"gamma":2.2}))]{let i=sample();let out=render_effect(name,i.clone(),&p).unwrap();assert_ne!(out.pixels,i.pixels,"{}",name);}}
#[test]fn theme_moves_toward_palette(){let pal=theme_lookup("Nord").unwrap();let mut i=RgbaImage::new(8,8);for p in i.pixels.chunks_exact_mut(4){p.copy_from_slice(&[200,20,180,255]);}let before=nearest(pal,[200,20,180]);let out=render_effect("theme",i,&json!({"theme":"Nord"})).unwrap();let c=[out.pixels[0],out.pixels[1],out.pixels[2]];assert!(nearest(pal,c)<before);}
#[test]fn preview_commit_discard_and_paths(){let root=temp();let cache=root.join("cache");let input=root.join("wall/pic.png");fs::create_dir_all(input.parent().unwrap()).unwrap();write_png(&sample(),&input).unwrap();let preview=effects_preview(&cache,&input,"invert",&json!({})).unwrap();assert_eq!(preview.parent().unwrap(),preview_dir(&cache));assert!(preview.file_name().unwrap().to_string_lossy().ends_with("-pic-invert.png"));let orig=read_png(&input).unwrap();let prev=read_png(&preview).unwrap();assert_eq!(prev.pixels[0],255-orig.pixels[0]);let finalp=effects_commit(&preview,&input,"invert",&json!({})).unwrap();assert_eq!(finalp,root.join("wall/effects/pic-invert.png"));assert!(finalp.exists());assert!(!preview.exists());let discard=effects_preview(&cache,&input,"grayscale",&json!({})).unwrap();effects_discard(&discard).unwrap();effects_discard(&discard).unwrap();assert!(!discard.exists());assert_eq!(effect_suffix("theme",&json!({"theme":"Tokyo Moon"})),"theme-tokyo-moon");assert_eq!(effect_suffix("theme",&json!({})),"theme-catppuccin");assert_eq!(effect_suffix("invert",&json!({})),"invert");assert_eq!(library_path(Path::new("/wall/pic.png"),"invert").unwrap(),PathBuf::from("/wall/effects/pic-invert.png"));assert!(library_path(Path::new("/"),"x").is_err());assert!(preview_path(Path::new("/c"),Path::new("/"),"x").is_err());let _=fs::remove_dir_all(root);}
fn nearest(pal:&[[u8;3]],c:[u8;3])->i32{pal.iter().map(|p|{let d0=c[0]as i32-p[0]as i32;let d1=c[1]as i32-p[1]as i32;let d2=c[2]as i32-p[2]as i32;d0*d0+d1*d1+d2*d2}).min().unwrap()}

#[test]fn transform_effects_resize_and_orient_pixels(){
    let img=sample();
    let flipped=render_effect("flip",img.clone(),&json!({})).unwrap();
    assert_ne!(flipped.pixels,img.pixels);
    let mirrored=render_effect("mirror",img.clone(),&json!({})).unwrap();
    assert_ne!(mirrored.pixels,img.pixels);
    let pix=render_effect("pixelate",img.clone(),&json!({"scale":4})).unwrap();
    assert_eq!(pix.pixels.len(),img.pixels.len());
    assert_ne!(pix.pixels,img.pixels);
    let bordered=render_effect("border",img.clone(),&json!({"thickness":3,"color":"#ff0000"})).unwrap();
    assert_eq!((bordered.width,bordered.height),(img.width+6,img.height+6));
    assert_eq!(&bordered.pixels[0..4],&[255,0,0,255]);
    let rounded=render_effect("round",img.clone(),&json!({"radius":5})).unwrap();
    assert_eq!(rounded.pixels.len(),img.pixels.len());
    assert!(render_effect("nope",img,&json!({})).is_err());
}
}
