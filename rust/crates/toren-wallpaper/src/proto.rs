use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
#[derive(Clone,Debug,Default,Deserialize,Serialize)] pub struct Request { #[serde(default)] pub method:String, #[serde(default)] pub params:Value, #[serde(default)] pub id:i64 }
#[derive(Clone,Debug,Serialize)] pub struct Response { pub id:i64, #[serde(skip_serializing_if="Option::is_none")] pub result:Option<Value>, #[serde(skip_serializing_if="Option::is_none")] pub error:Option<RpcError> }
#[derive(Clone,Debug,Serialize)] pub struct RpcError { pub code:i32,pub message:String }
#[derive(Clone,Debug,Serialize)] pub struct Event { pub event:String,pub data:Value }
pub fn ok(id:i64,result:Value)->Response { Response{id,result:Some(result),error:None} }
pub fn err(id:i64,code:i32,msg:impl Into<String>)->Response { Response{id,result:None,error:Some(RpcError{code,message:msg.into()})} }
pub fn params(req:&Request)->Map<String,Value> { req.params.as_object().cloned().unwrap_or_default() }
pub fn str_param(p:&Map<String,Value>,k:&str,d:&str)->String{p.get(k).and_then(Value::as_str).unwrap_or(d).into()}
pub fn bool_param(p:&Map<String,Value>,k:&str,d:bool)->bool{p.get(k).and_then(Value::as_bool).unwrap_or(d)}
pub fn int_param(p:&Map<String,Value>,k:&str,d:i64)->i64{p.get(k).and_then(Value::as_i64).or_else(||p.get(k).and_then(Value::as_f64).map(|n|n as i64)).unwrap_or(d)}
pub fn strs_param(p:&Map<String,Value>,k:&str)->Vec<String>{p.get(k).and_then(Value::as_array).map(|a|a.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default()}
