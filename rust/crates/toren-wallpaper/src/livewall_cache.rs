use crate::config::cache_home;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime,UNIX_EPOCH};
pub fn livewall_cache_dir()->PathBuf{cache_home().join("toren/wallpaper/livewall")}
pub fn prune_livewall_cache(days:i64)->(usize,u64){let dir=livewall_cache_dir();let Ok(entries)=fs::read_dir(dir)else{return(0,0)};let cutoff=SystemTime::now().checked_sub(std::time::Duration::from_secs(days.max(0)as u64*86400)).unwrap_or(UNIX_EPOCH);let(mut removed,mut freed)=(0,0);for e in entries.flatten(){if e.path().is_dir(){continue;}let Ok(m)=e.metadata()else{continue};if days>0&&m.modified().map(|t|t>=cutoff).unwrap_or(true){continue;}if fs::remove_file(e.path()).is_ok(){removed+=1;freed+=m.len();}}(removed,freed)}
#[cfg(test)]mod tests{use super::*;#[test]fn clears_cache_with_nonpositive_retention(){let _lock=crate::TEST_ENV_LOCK.lock().unwrap();let root=std::env::temp_dir().join(format!("toren-prune-{}",std::process::id()));let _=fs::remove_dir_all(&root);let _env=crate::TestEnv::set("XDG_CACHE_HOME",&root);let d=livewall_cache_dir();fs::create_dir_all(&d).unwrap();fs::write(d.join("one"),b"x").unwrap();fs::write(d.join("two"),b"yz").unwrap();assert_eq!(prune_livewall_cache(0),(2,3));let _=fs::remove_dir_all(root);}
#[test]
fn prunes_by_age_then_clears_remaining(){
    let _lock=crate::TEST_ENV_LOCK.lock().unwrap();
    let root=std::env::temp_dir().join(format!("toren-prune-age-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
    let _env=crate::TestEnv::set("XDG_CACHE_HOME",&root);
    let d=livewall_cache_dir();
    fs::create_dir_all(&d).unwrap();
    let mk=|name:&str,age_secs:u64|{let p=d.join(name);fs::write(&p,b"x").unwrap();let mt=SystemTime::now()-std::time::Duration::from_secs(age_secs);fs::OpenOptions::new().write(true).open(&p).unwrap().set_modified(mt).unwrap();p};
    let old=mk("old.mp4",40*24*3600);
    let fresh=mk("fresh.mp4",2*24*3600);
    assert_eq!(prune_livewall_cache(30),(1,1));
    assert!(!old.exists());
    assert!(fresh.exists());
    assert_eq!(prune_livewall_cache(0),(1,1));
    assert_eq!(fs::read_dir(&d).unwrap().count(),0);
    let _=fs::remove_dir_all(root);
}
}
