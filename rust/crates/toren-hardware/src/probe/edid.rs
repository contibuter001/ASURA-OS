use serde::{Deserialize, Serialize};
use std::io;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Panel {
    pub connector:String,
    #[serde(skip_serializing_if="String::is_empty")] pub card:String,
    pub present:bool,
    #[serde(skip_serializing_if="String::is_empty")] pub connected:String,
    #[serde(skip_serializing_if="String::is_empty")] pub manufacturer:String,
    #[serde(skip_serializing_if="String::is_empty")] pub product_code:String,
    #[serde(skip_serializing_if="String::is_empty")] pub monitor_name:String,
    #[serde(skip_serializing_if="String::is_empty")] pub serial_token:String,
    #[serde(skip_serializing_if="is_zero_i32")] pub width:i32,
    #[serde(skip_serializing_if="is_zero_i32")] pub height:i32,
    #[serde(skip_serializing_if="is_zero_f64")] pub refresh_hz:f64,
    pub has_range_limits:bool,
    pub internal:bool,
    #[serde(skip_serializing_if="String::is_empty")] pub internal_evidence:String,
    #[serde(skip_serializing_if="is_zero_i32")] pub max_brightness:i32,
    #[serde(skip_serializing_if="String::is_empty")] pub backlight_device:String,
    #[serde(skip_serializing_if="Vec::is_empty")] pub modes:Vec<String>,
}
fn is_zero_i32(v:&i32)->bool{*v==0} fn is_zero_f64(v:&f64)->bool{*v==0.0}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EdidInfo {pub manufacturer:String,pub product_code:String,pub monitor_name:String,pub serial_token:String,pub width:i32,pub height:i32,pub refresh_hz:f64,pub has_range_limits:bool}

pub fn edid(fs:&super::Fs)->io::Result<Vec<Panel>> {
    let names=fs.entries("class/drm")?; let backs=fs.entries("class/backlight")?;
    let mut backlight=String::new();let mut max=0;
    if backs.len()==1 {backlight=backs[0].clone();max=fs.read_int(&format!("class/backlight/{backlight}/max_brightness")).ok().flatten().unwrap_or(0) as i32;}
    let mut result=Vec::new();
    for name in names {
        let Some((card,_))=split_connector(&name) else{continue};
        let mut panel=Panel{connector:name.clone(),card:card.to_owned(),backlight_device:backlight.clone(),max_brightness:max,..Panel::default()};
        if let Ok(Some(v))=fs.read_string(&format!("class/drm/{name}/status")){panel.connected=v;}
        if let Ok(Some(v))=fs.read_string(&format!("class/drm/{name}/modes")){panel.modes=v.split_whitespace().map(str::to_owned).collect();}
        let Some(bytes)=fs.read_bytes(&format!("class/drm/{name}/edid"))? else{result.push(panel);continue};
        if bytes.is_empty() || !matches!(bytes.len(),128|256) {result.push(panel);continue;}
        let Ok(info)=parse_edid(&bytes) else{result.push(panel);continue};
        panel.present=true;panel.manufacturer=info.manufacturer;panel.product_code=info.product_code;panel.monitor_name=info.monitor_name;panel.serial_token=info.serial_token;panel.width=info.width;panel.height=info.height;panel.refresh_hz=info.refresh_hz;panel.has_range_limits=info.has_range_limits;
        panel.internal_evidence=embedded_prefix(&name).to_owned();panel.internal=!panel.internal_evidence.is_empty();result.push(panel);
    }
    Ok(result)
}

pub fn parse_edid(block:&[u8])->Result<EdidInfo,String> {
    let mut out=EdidInfo::default(); if !matches!(block.len(),128|256){return Err(format!("edid: block is {} bytes; want 128 or 256",block.len()));}
    if block[0]!=0||block[1]!=0xff{return Err("edid: missing 00 FF header".into());}
    if block[8]>>3==2 {
        let a=((block[9]>>5)&7)<<2|(block[8]&3);let b=block[9]&31;let c=block[10]&31;
        if (1..=26).contains(&a)&&(1..=26).contains(&b)&&(1..=26).contains(&c){out.manufacturer=String::from_utf8(vec![b'A'+a-1,b'A'+b-1,b'A'+c-1]).unwrap_or_default();}
    }
    out.product_code=format!("{:04x}",u16::from_le_bytes([block[10],block[11]]));
    let serial=u32::from_le_bytes([block[12],block[13],block[14],block[15]]).to_string();out.serial_token=super::dmi::hash_identifier("edid_serial",&serial);
    for i in 0..4 {let off=54+i*18;let d=&block[off..off+18];match (d[0],d[1]) {
        (0xff,0xff)=>{},(0xff,0xfc)=>out.monitor_name=parse_monitor_name(&d[2..]),(0xff,0xfd)=>out.has_range_limits=true,
        (0,0) if d[2]==0=>match d[3]{0xfc=>out.monitor_name=parse_monitor_name(&d[5..]),0xfd=>out.has_range_limits=true,_=>{}},
        _=>{let clock=u16::from_le_bytes([d[0],d[1]]) as f64*10_000.0;let (ha,va,ht,vt)=if d[4]>=0x10||d[7]>=0x10 {
            let ha=d[2] as i32|(((d[4]&0xf0) as i32)<<4);let hb=d[3] as i32|(((d[4]&0x0f) as i32)<<8);let va=d[5] as i32|(((d[7]&0xf0) as i32)<<4);let vb=d[6] as i32|(((d[7]&0x0f) as i32)<<8);(ha,va,ha+hb,va+vb)
        }else{(d[2] as i32|((d[4] as i32)<<8),d[3] as i32|((d[5] as i32)<<8),u16::from_le_bytes([d[10],d[11]]) as i32,u16::from_le_bytes([d[12],d[13]]) as i32)};
        if out.width==0&&ha>0&&va>0{out.width=ha;out.height=va;if clock>0.0&&ht>0&&vt>0{out.refresh_hz=clock/(ht as f64*vt as f64);}}
        }
    }}
    Ok(out)
}

fn parse_monitor_name(raw:&[u8])->String {let raw=&raw[..raw.len().min(13)];let end=raw.iter().position(|b|*b==10).unwrap_or(raw.len());String::from_utf8_lossy(&raw[..end]).trim().to_owned()}
fn split_connector(name:&str)->Option<(&str,bool)>{if !name.starts_with("card"){return None;}let rest=&name[4..];let dash=rest.find('-')?;Some((&name[..4+dash],true))}
fn embedded_prefix(name:&str)->&'static str {for (needle,value) in [("eDP-","eDP"),("LVDS-","LVDS"),("DSI-","DSI")] {if name.contains(needle){return value}} ""}
