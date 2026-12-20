use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmiClass { Kept, Mapped, Hashed, NotRead, Duplicate }

pub static DMI_POLICY: &[(&str, DmiClass)] = &[
    ("sys_vendor",DmiClass::Kept),("product_name",DmiClass::Kept),("product_version",DmiClass::Kept),
    ("product_family",DmiClass::Kept),("product_sku",DmiClass::Kept),("board_vendor",DmiClass::Kept),
    ("board_name",DmiClass::Kept),("board_version",DmiClass::Kept),("chassis_type",DmiClass::Mapped),
    ("bios_vendor",DmiClass::Kept),("bios_version",DmiClass::Kept),("bios_date",DmiClass::Kept),
    ("bios_release",DmiClass::Kept),("ec_firmware_release",DmiClass::Kept),("product_uuid",DmiClass::Hashed),
    ("product_serial",DmiClass::NotRead),("board_serial",DmiClass::NotRead),("chassis_serial",DmiClass::NotRead),
    ("chassis_asset_tag",DmiClass::NotRead),("board_asset_tag",DmiClass::NotRead),("modalias",DmiClass::NotRead),
    ("chassis_vendor",DmiClass::Duplicate),("chassis_version",DmiClass::Duplicate),("uevent",DmiClass::Duplicate),
];

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Fields {
    #[serde(skip_serializing_if="String::is_empty")] pub sys_vendor: String,
    #[serde(skip_serializing_if="String::is_empty")] pub product_name: String,
    #[serde(skip_serializing_if="String::is_empty")] pub product_version: String,
    #[serde(skip_serializing_if="String::is_empty")] pub product_family: String,
    #[serde(skip_serializing_if="String::is_empty")] pub product_sku: String,
    #[serde(skip_serializing_if="String::is_empty")] pub board_vendor: String,
    #[serde(skip_serializing_if="String::is_empty")] pub board_name: String,
    #[serde(skip_serializing_if="String::is_empty")] pub board_version: String,
    #[serde(skip_serializing_if="String::is_empty")] pub chassis_type: String,
    #[serde(skip_serializing_if="String::is_empty")] pub bios_vendor: String,
    #[serde(skip_serializing_if="String::is_empty")] pub bios_version: String,
    #[serde(skip_serializing_if="String::is_empty")] pub bios_date: String,
    #[serde(skip_serializing_if="String::is_empty")] pub bios_release: String,
    #[serde(skip_serializing_if="String::is_empty")] pub ec_firmware_release: String,
    #[serde(skip)] pub product_uuid_hash: String,
    pub present: bool,
}

pub fn chassis_type_name(raw: i64) -> Option<&'static str> {
    match raw { 3=>Some("desktop"),4=>Some("low-profile desktop"),5=>Some("pizza box"),6=>Some("mini tower"),7=>Some("tower"),8=>Some("portable"),9=>Some("laptop"),10=>Some("notebook"),11=>Some("hand held"),12=>Some("docking station"),13=>Some("all-in-one"),14=>Some("sub-notebook"),30=>Some("tablet"),31=>Some("convertible"),32=>Some("detachable"),34=>Some("embedded"),35=>Some("mini PC"),_=>None }
}

pub fn dmi(fs: &super::Fs) -> io::Result<Fields> {
    let mut out = Fields::default();
    let names = fs.entries("class/dmi/id")?;
    if names.is_empty() { return Ok(out); }
    for name in names {
        let Some(class) = DMI_POLICY.iter().find(|(n,_)| *n == name).map(|(_,c)| *c) else { continue };
        if class == DmiClass::NotRead { continue; }
        let Some(raw) = fs.read_string(&format!("class/dmi/id/{name}"))? else { continue };
        if raw.is_empty() { continue; }
        match name.as_str() {
            "sys_vendor"=>out.sys_vendor=raw,"product_name"=>out.product_name=raw,"product_version"=>out.product_version=raw,
            "product_family"=>out.product_family=raw,"product_sku"=>out.product_sku=raw,"board_vendor"=>out.board_vendor=raw,
            "board_name"=>out.board_name=raw,"board_version"=>out.board_version=raw,"bios_vendor"=>out.bios_vendor=raw,
            "bios_version"=>out.bios_version=raw,"bios_date"=>out.bios_date=raw,"bios_release"=>out.bios_release=raw,
            "ec_firmware_release"=>out.ec_firmware_release=raw,
            "chassis_type"=>if let Some(n)=fs.read_int("class/dmi/id/chassis_type")? { out.chassis_type=chassis_type_name(n).unwrap_or_default().to_owned(); },
            "product_uuid"=>out.product_uuid_hash=hash_identifier("product_uuid", &raw), _=>{}
        }
    }
    out.present = !out.sys_vendor.is_empty() || !out.product_name.is_empty() || !out.product_version.is_empty() || !out.product_family.is_empty();
    Ok(out)
}

pub fn parse_bios_date(value: &str) -> Result<(i32,u32,u32), String> {
    if value.is_empty() { return Err("bios_date: empty".into()); }
    if value.len()!=10 || value.as_bytes().get(2)!=Some(&b'/') || value.as_bytes().get(5)!=Some(&b'/') ||
        !value.bytes().enumerate().all(|(i,b)| i==2 || i==5 || b.is_ascii_digit()) { return Err(format!("bios_date: {value:?} is not MM/DD/YYYY")); }
    let month=value[0..2].parse::<u32>().unwrap_or(0);let day=value[3..5].parse::<u32>().unwrap_or(0);let year=value[6..10].parse::<i32>().unwrap_or(0);
    if !valid_date(year,month,day){return Err(format!("bios_date: {value:?} is not MM/DD/YYYY"))} Ok((year,month,day))
}
fn valid_date(year:i32,month:u32,day:u32)->bool{if !(1..=12).contains(&month){return false}let leap=year%4==0&&(year%100!=0||year%400==0);let max=match month{2=>if leap{29}else{28},4|6|9|11=>30,_=>31};(1..=max).contains(&day)}

pub fn hash_identifier(field: &str, value: &str) -> String {
    let mut bytes=b"toren/hardware-reader/v1\0".to_vec(); bytes.extend_from_slice(field.as_bytes()); bytes.push(0); bytes.extend_from_slice(value.as_bytes());
    crate::redact::sha256(&bytes)[..8].iter().map(|b|format!("{b:02x}")).collect()
}

pub fn read_all_raw_dmi(fs: &super::Fs) -> io::Result<BTreeMap<String,String>> {
    let mut out=BTreeMap::new();
    for name in fs.entries("class/dmi/id")? { if let Some(value)=fs.read_string(&format!("class/dmi/id/{name}"))? { out.insert(name,value); } }
    Ok(out)
}

