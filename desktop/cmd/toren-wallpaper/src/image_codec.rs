use std::fs;
use std::path::Path;
use std::os::raw::{c_int,c_ulong};

#[derive(Clone,Debug,PartialEq)] pub struct RgbaImage {pub width:usize,pub height:usize,pub pixels:Vec<u8>}
impl RgbaImage {
    pub fn new(width:usize,height:usize)->Self{Self{width,height,pixels:vec![0;width.saturating_mul(height).saturating_mul(4)]}}
    #[cfg(test)]
    pub fn offset(&self,x:usize,y:usize)->usize{(y*self.width+x)*4}
}

#[link(name="z")]
extern "C" { fn uncompress(dest:*mut u8,dest_len:*mut c_ulong,source:*const u8,source_len:c_ulong)->c_int; fn compress2(dest:*mut u8,dest_len:*mut c_ulong,source:*const u8,source_len:c_ulong,level:c_int)->c_int; }

pub fn read_png(path:&Path)->Result<RgbaImage,String>{decode_png(&fs::read(path).map_err(|e|e.to_string())?)}
pub fn decode_png(b:&[u8])->Result<RgbaImage,String>{
    if b.get(..8)!=Some(b"\x89PNG\r\n\x1a\n"){return Err("not a PNG image".into());}
    let mut p=8;let(mut w,mut h,mut depth,mut color,mut interlace)=(0usize,0usize,0u8,0u8,0u8);let mut idat=Vec::new();let mut palette=Vec::new();let mut trans=Vec::new();
    while p+12<=b.len(){let n=u32::from_be_bytes(b[p..p+4].try_into().unwrap()) as usize;if p+12+n>b.len(){return Err("truncated PNG chunk".into());}let typ=&b[p+4..p+8];let data=&b[p+8..p+8+n];match typ{b"IHDR"=>{w=u32::from_be_bytes(data[0..4].try_into().unwrap()) as usize;h=u32::from_be_bytes(data[4..8].try_into().unwrap()) as usize;depth=data[8];color=data[9];interlace=data[12];},b"IDAT"=>idat.extend_from_slice(data),b"PLTE"=>palette=data.to_vec(),b"tRNS"=>trans=data.to_vec(),b"IEND"=>break,_=>{}}p+=12+n;}
    if w==0||h==0||depth!=8||interlace!=0{return Err("unsupported PNG dimensions, bit depth, or interlace".into());}
    let channels=match color{0=>1,2=>3,3=>1,4=>2,6=>4,_=>return Err(format!("unsupported PNG color type {color}"))};
    let row=w.checked_mul(channels).ok_or("image too large")?;let expected=(row+1).checked_mul(h).ok_or("image too large")?;let mut raw=vec![0u8;expected];let mut out_len=expected as c_ulong;
    let rc=unsafe{uncompress(raw.as_mut_ptr(),&mut out_len,idat.as_ptr(),idat.len() as c_ulong)};if rc!=0||out_len as usize!=expected{return Err(format!("PNG inflate failed ({rc})"));}
    let mut decoded=vec![0u8;row*h];for y in 0..h{let src=y*(row+1);let filter=raw[src];for x in 0..row{let a=if x>=channels{decoded[y*row+x-channels]}else{0};let b=if y>0{decoded[(y-1)*row+x]}else{0};let c=if y>0&&x>=channels{decoded[(y-1)*row+x-channels]}else{0};let v=raw[src+1+x];decoded[y*row+x]=match filter{0=>v,1=>v.wrapping_add(a),2=>v.wrapping_add(b),3=>v.wrapping_add(((a as u16+b as u16)/2)as u8),4=>v.wrapping_add(paeth(a,b,c)),_=>return Err("unknown PNG filter".into())};}}
    let mut image=RgbaImage::new(w,h);for i in 0..w*h{let s=i*channels;let d=i*4;match color{0=>{image.pixels[d]=decoded[s];image.pixels[d+1]=decoded[s];image.pixels[d+2]=decoded[s];image.pixels[d+3]=255;},2=>{image.pixels[d..d+3].copy_from_slice(&decoded[s..s+3]);image.pixels[d+3]=255;},3=>{let ix=decoded[s] as usize*3;if ix+2>=palette.len(){return Err("invalid PNG palette index".into());}image.pixels[d..d+3].copy_from_slice(&palette[ix..ix+3]);image.pixels[d+3]=trans.get(ix/3).copied().unwrap_or(255);},4=>{image.pixels[d]=decoded[s];image.pixels[d+1]=decoded[s];image.pixels[d+2]=decoded[s];image.pixels[d+3]=decoded[s+1];},6=>image.pixels[d..d+4].copy_from_slice(&decoded[s..s+4]),_=>{}}}
    Ok(image)
}
fn paeth(a:u8,b:u8,c:u8)->u8{let p=a as i32+b as i32-c as i32;let pa=(p-a as i32).abs();let pb=(p-b as i32).abs();let pc=(p-c as i32).abs();if pa<=pb&&pa<=pc{a}else if pb<=pc{b}else{c}}
pub fn write_png(image:&RgbaImage,path:&Path)->Result<(),String>{fs::write(path,encode_png(image)?).map_err(|e|e.to_string())}
pub fn encode_png(image:&RgbaImage)->Result<Vec<u8>,String>{
    if image.width==0||image.height==0{return Err("empty image".into());}let mut raw=Vec::with_capacity((image.width*4+1)*image.height);for y in 0..image.height{raw.push(0);let i=y*image.width*4;raw.extend_from_slice(&image.pixels[i..i+image.width*4]);}
    let cap=raw.len()+raw.len()/100+128;let mut compressed=vec![0u8;cap];let mut clen=cap as c_ulong;let rc=unsafe{compress2(compressed.as_mut_ptr(),&mut clen,raw.as_ptr(),raw.len()as c_ulong,6)};if rc!=0{return Err(format!("PNG deflate failed ({rc})"));}compressed.truncate(clen as usize);
    let mut out=b"\x89PNG\r\n\x1a\n".to_vec();let mut ihdr=Vec::with_capacity(13);ihdr.extend_from_slice(&(image.width as u32).to_be_bytes());ihdr.extend_from_slice(&(image.height as u32).to_be_bytes());ihdr.extend_from_slice(&[8,6,0,0,0]);chunk(&mut out,b"IHDR",&ihdr);chunk(&mut out,b"IDAT",&compressed);chunk(&mut out,b"IEND",&[]);Ok(out)
}
fn chunk(out:&mut Vec<u8>,kind:&[u8;4],data:&[u8]){out.extend_from_slice(&(data.len()as u32).to_be_bytes());out.extend_from_slice(kind);out.extend_from_slice(data);let mut crc=!0u32;for b in kind.iter().chain(data){crc^=*b as u32;for _ in 0..8{crc=if crc&1!=0{(crc>>1)^0xedb88320}else{crc>>1};}}out.extend_from_slice(&(!crc).to_be_bytes());}

#[cfg(test)]mod tests{use super::*;#[test]fn round_trip_rgba(){let mut x=RgbaImage::new(3,2);for(i,p)in x.pixels.iter_mut().enumerate(){*p=(i*7)as u8;}let b=encode_png(&x).unwrap();assert_eq!(decode_png(&b).unwrap(),x);assert_eq!(x.offset(2,1),20);}}
