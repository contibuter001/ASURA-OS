use std::io;

pub fn modules(fs:&super::Fs)->io::Result<Vec<String>> {
    if let Ok(names)=fs.entries("module") { if !names.is_empty(){return Ok(names)} }
    for path in ["modules.txt","proc/modules"] {if let Ok(Some(raw))=fs.read_string(path) {let result=raw.lines().filter_map(|line|{let l=line.trim();if l.is_empty()||l.starts_with('#'){None}else{l.split_whitespace().next().map(str::to_owned)}}).collect::<Vec<_>>();if !result.is_empty(){return Ok(result)}}}
    Ok(Vec::new())
}
