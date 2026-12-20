use serde::{Deserialize, Serialize};
use std::io;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct UsbDevice {
    pub name:String,
    #[serde(skip_serializing_if="String::is_empty")] pub id_vendor:String,
    #[serde(skip_serializing_if="String::is_empty")] pub id_product:String,
    #[serde(skip_serializing_if="String::is_empty")] pub bcd_device:String,
    #[serde(skip_serializing_if="String::is_empty")] pub manufacturer:String,
    #[serde(skip_serializing_if="String::is_empty")] pub product:String,
    #[serde(skip_serializing_if="String::is_empty")] pub busnum:String,
    #[serde(skip_serializing_if="String::is_empty")] pub devnum:String,
    #[serde(skip_serializing_if="String::is_empty")] pub speed:String,
    #[serde(skip_serializing_if="String::is_empty")] pub version:String,
    #[serde(skip_serializing_if="String::is_empty")] pub driver:String,
    pub authorized:bool,
    pub topology:UsbTopology,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct UsbTopology { #[serde(skip_serializing_if="is_zero")] pub bus:u32, #[serde(skip_serializing_if="is_zero")] pub port:u32, #[serde(skip_serializing_if="is_zero")] pub interface:u32, pub is_root_hub:bool, #[serde(skip_serializing_if="is_zero")] pub depth:u32 }
fn is_zero(v:&u32)->bool{*v==0}

pub fn usb(fs:&super::Fs)->io::Result<Vec<UsbDevice>> {
    let mut result=Vec::new();
    for name in fs.entries("bus/usb/devices")? {
        let base=format!("bus/usb/devices/{name}"); let mut d=UsbDevice{name:name.clone(),topology:parse_usb_name(&name),..UsbDevice::default()};
        for (attr,field) in [("idVendor",0),("idProduct",1),("bcdDevice",2),("manufacturer",3),("product",4),("busnum",5),("devnum",6),("speed",7),("version",8)] {
            if let Some(v)=fs.read_string(&format!("{base}/{attr}"))? { match field {0=>d.id_vendor=v,1=>d.id_product=v,2=>d.bcd_device=v,3=>d.manufacturer=v,4=>d.product=v,5=>d.busnum=v,6=>d.devnum=v,7=>d.speed=v,_=>d.version=v} }
        }
        d.driver=fs.read_link(&format!("{base}/driver"))?;
        if let Some(value)=fs.read_string(&format!("{base}/authorized"))? {d.authorized=value!="0";}
        result.push(d);
    }
    Ok(result)
}

pub fn parse_usb_name(name:&str)->UsbTopology {
    let mut t=UsbTopology::default();
    if let Some(bus)=name.strip_prefix("usb") {t.is_root_hub=true;t.bus=atoi_default(bus);return t;}
    let (dev, interface)=name.split_once(':').map(|(a,b)|(a,Some(b))).unwrap_or((name,None));
    let Some((bus,ports))=dev.split_once('-') else{return t};
    t.bus=atoi_default(bus); let parts=ports.split('.').collect::<Vec<_>>(); t.depth=parts.len() as u32; t.port=parts.first().map(|v|atoi_default(v)).unwrap_or_default();
    if let Some(i)=interface {t.interface=atoi_default(i.split_once('.').map(|(a,_)|a).unwrap_or(i));} t
}
fn atoi_default(v:&str)->u32 { if v.is_empty()||v.len()>9||!v.bytes().all(|b|b.is_ascii_digit()){0}else{v.parse().unwrap_or(0)} }
