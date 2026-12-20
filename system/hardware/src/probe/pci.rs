use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::Path;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Device {
    pub address: String,
    #[serde(skip_serializing_if="String::is_empty")] pub vendor: String,
    #[serde(skip_serializing_if="String::is_empty")] pub device: String,
    #[serde(skip_serializing_if="String::is_empty")] pub class: String,
    #[serde(skip_serializing_if="String::is_empty")] pub subsystem_vendor: String,
    #[serde(skip_serializing_if="String::is_empty")] pub subsystem_device: String,
    #[serde(skip_serializing_if="String::is_empty")] pub revision: String,
    #[serde(skip_serializing_if="String::is_empty")] pub driver: String,
    #[serde(skip_serializing_if="Vec::is_empty")] pub candidate_modules: Vec<String>,
    pub boot_vga: bool,
    pub is_virtual_function: bool,
}
impl Device {
    pub fn is_display(&self)->bool { self.class=="0300" || self.class=="0302" }
    pub fn is_network(&self)->bool { self.class=="0200" || self.class=="0280" }
    pub fn is_wireless(&self)->bool { self.class=="0280" }
    pub fn is_audio(&self)->bool { self.class=="0403" }
    pub fn is_storage(&self)->bool { self.class=="0106" || self.class=="0108" }
    pub fn is_usb_host(&self)->bool { self.class=="0c03" || self.class=="0c04" }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AliasRule { pub pattern: String, pub module: String }

pub fn normalize_pci_class(value:&str)->String {
    let v=value.trim().strip_prefix("0x").or_else(||value.trim().strip_prefix("0X")).unwrap_or(value.trim());
    v.chars().take(4).collect()
}

pub fn pci(fs:&super::Fs, rules:&[AliasRule])->io::Result<Vec<Device>> {
    let mut devices=Vec::new();
    for address in fs.entries("bus/pci/devices")? {
        let base=format!("bus/pci/devices/{address}"); let mut d=Device{address:address.clone(),..Device::default()};
        for (attr,field) in [("vendor",0),("device",1),("class",2),("subsystem_vendor",3),("subsystem_device",4),("revision",5)] {
            if let Some(v)=fs.read_string(&format!("{base}/{attr}"))? { match field {0=>d.vendor=v,1=>d.device=v,2=>d.class=v,3=>d.subsystem_vendor=v,4=>d.subsystem_device=v,_=>d.revision=v} }
        }
        d.class=normalize_pci_class(&d.class);
        d.driver=fs.read_link(&format!("{base}/driver"))?;
        if let Some(alias)=fs.read_string(&format!("{base}/modalias"))? { d.candidate_modules=candidate_modules(&alias,rules); }
        d.boot_vga=fs.read_int(&format!("{base}/boot_vga"))?==Some(1);
        d.is_virtual_function=fs.exists(&format!("{base}/virtfn")); devices.push(d);
    }
    Ok(devices)
}

pub fn alias_rules(path:impl AsRef<Path>)->io::Result<Vec<AliasRule>> {
    let data=match fs::read_to_string(path) { Ok(v)=>v,Err(e) if e.kind()==io::ErrorKind::NotFound || e.kind()==io::ErrorKind::PermissionDenied=>return Ok(Vec::new()),Err(e)=>return Err(e) };
    Ok(data.lines().filter_map(|line| { let line=line.trim(); if line.is_empty()||line.starts_with('#') {return None} let (pat,module)=line.split_once(' ')?; let module=module.trim(); if module.is_empty(){None}else{Some(AliasRule{pattern:pat.to_owned(),module:module.to_owned()})} }).collect())
}

pub fn candidate_modules(modalias:&str,rules:&[AliasRule])->Vec<String> {
    if modalias.is_empty(){return Vec::new()} let mut names=Vec::new();
    for rule in rules { if !rule.module.is_empty() && crate::util::glob_match(&rule.pattern,modalias)==Some(true) && !names.contains(&rule.module) {names.push(rule.module.clone());} }
    names.sort(); names
}
