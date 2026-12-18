use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Tree { pub present:bool, #[serde(skip_serializing_if="String::is_empty")] pub model:String, #[serde(skip_serializing_if="Vec::is_empty")] pub compatible:Vec<String> }
impl Tree { pub fn identity_fields(&self)->BTreeMap<String,String>{let mut m=BTreeMap::new();if !self.model.is_empty(){m.insert("product_name".into(),self.model.clone());}if let Some(v)=self.compatible.first(){m.insert("sys_vendor".into(),v.clone());}m} }
pub fn device_tree(fs:&super::Fs)->io::Result<Tree>{let mut t=Tree::default();if !fs.exists("firmware/devicetree/base"){return Ok(t)}t.present=true;if let Some(v)=fs.read_bytes("firmware/devicetree/base/model")?{t.model=first_device_tree_string(&v);}if let Some(v)=fs.read_bytes("firmware/devicetree/base/compatible")?{t.compatible=device_tree_strings(&v);}Ok(t)}
pub fn first_device_tree_string(raw:&[u8])->String{device_tree_strings(raw).into_iter().next().unwrap_or_default()}
pub fn device_tree_strings(raw:&[u8])->Vec<String>{raw.split(|b|*b==0).map(|part|String::from_utf8_lossy(part).trim().to_owned()).filter(|s|!s.is_empty()).collect()}
