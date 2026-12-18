use serde::{Deserialize, Serialize};
use std::io;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AcpiState {
    pub present:bool,
    #[serde(skip_serializing_if="Vec::is_empty")] pub tables:Vec<String>,
    #[serde(skip_serializing_if="Vec::is_empty")] pub sleep_states:Vec<String>,
    #[serde(skip_serializing_if="String::is_empty")] pub mem_sleep:String,
    #[serde(skip_serializing_if="String::is_empty")] pub default_mem_sleep:String,
    #[serde(skip_serializing_if="String::is_empty")] pub platform_profile:String,
    #[serde(skip_serializing_if="Vec::is_empty")] pub platform_profile_choices:Vec<String>,
    pub backlight_graphics:bool,
    pub fpdt_present:bool,
}
pub fn acpi(fs:&super::Fs)->io::Result<AcpiState> {
    let mut s=AcpiState::default(); s.tables=fs.entries("firmware/acpi/tables")?; s.present=fs.exists("firmware/acpi"); s.fpdt_present=s.tables.iter().any(|x|x=="FPDT");
    if let Some(v)=fs.read_string("power/state")?{s.sleep_states=v.split_whitespace().map(str::to_owned).collect();}
    if let Some(v)=fs.read_string("power/mem_sleep")?{s.default_mem_sleep=default_mem_sleep(&v);s.mem_sleep=v;}
    if let Some(v)=fs.read_string("firmware/acpi/platform_profile")?{s.platform_profile=v;}
    if let Some(v)=fs.read_string("firmware/acpi/platform_profile_choices")?{s.platform_profile_choices=v.split_whitespace().map(str::to_owned).collect();}
    s.backlight_graphics=!fs.entries("class/backlight")?.is_empty(); Ok(s)
}
pub fn default_mem_sleep(mask:&str)->String { mask.split_whitespace().find_map(|t|t.strip_prefix('[').and_then(|v|v.strip_suffix(']')).filter(|v|!v.is_empty()).map(str::to_owned)).unwrap_or_default() }
