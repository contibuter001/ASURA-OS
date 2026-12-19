use crate::error::{err, Result};
use crate::util::{atomic_write, config_home};
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

fn profile_dir() -> PathBuf {
    config_home().join("toren")
}

pub fn profile_config_path() -> PathBuf {
    profile_dir().join("profile.json")
}

pub fn profile_hero_dir() -> PathBuf {
    profile_dir().join("profile")
}

#[derive(Deserialize)]
struct ProfileModel {
    #[serde(default)]
    hero: Hero,
}

#[derive(Default, Deserialize)]
struct Hero {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    source: String,
}

#[derive(Serialize, Deserialize)]
struct TorenHero {
    name: String,
    b64: String,
}

#[derive(Serialize)]
struct TorenEnvelopeOut<'a> {
    torenprofile: i32,
    profile: &'a serde_json::value::RawValue,
    hero: Option<TorenHero>,
}

#[derive(Deserialize)]
struct TorenEnvelope {
    #[serde(default)]
    torenprofile: i32,
    #[serde(default)]
    profile: Option<Box<serde_json::value::RawValue>>,
    hero: Option<TorenHero>,
}

pub fn export_profile(dst_path: &str) -> Result<()> {
    let raw = match fs::read(profile_config_path()) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => b"{}".to_vec(),
        Err(e) => return Err(e.into()),
    };
    let m: ProfileModel = serde_json::from_slice(&raw)
        .map_err(|e| err(format!("profile.json is not valid JSON: {e}")))?;
    let profile = serde_json::value::RawValue::from_string(String::from_utf8_lossy(&raw).into_owned())
        .unwrap_or_else(|_| serde_json::value::RawValue::from_string("{}".into()).unwrap());
    let mut env = TorenEnvelopeOut {
        torenprofile: 1,
        profile: profile.as_ref(),
        hero: None,
    };
    if m.hero.kind == "custom" && !m.hero.source.is_empty() {
        let name = PathBuf::from(&m.hero.source)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if let Ok(img) = fs::read(profile_hero_dir().join(&name)) {
            env.hero = Some(TorenHero {
                name,
                b64: base64::engine::general_purpose::STANDARD.encode(img),
            });
        }
    }
    let out = serde_json::to_vec(&env)?;
    atomic_write(dst_path, &out, 0o644)
}

pub fn import_profile(src_path: &str) -> Result<()> {
    let raw = fs::read(src_path)?;
    let env: TorenEnvelope = serde_json::from_slice(&raw)
        .map_err(|e| err(format!("not a valid .torenprofile file: {e}")))?;
    if env.torenprofile != 1 {
        return Err(err("not a .torenprofile file (torenprofile != 1)"));
    }
    let mut hero_bytes = None;
    if let Some(hero) = &env.hero {
        if hero.name.is_empty() {
            return Err(err(".torenprofile hero is missing a name"));
        }
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(&hero.b64)
            .map_err(|e| err(format!(".torenprofile hero image is not valid base64: {e}")))?;
        hero_bytes = Some((hero.name.clone(), decoded));
    }
    let profile = match env.profile {
        Some(p) if p.get() != "null" && !p.get().is_empty() => p.get().as_bytes().to_vec(),
        _ => b"{}".to_vec(),
    };
    if let Some((name, bytes)) = hero_bytes {
        let hero_path = profile_hero_dir().join(
            PathBuf::from(&name)
                .file_name()
                .unwrap_or_default(),
        );
        atomic_write(hero_path, &bytes, 0o644)?;
    }
    atomic_write(profile_config_path(), &profile, 0o644)
}

pub fn run_profile(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(err("profile needs export|import"));
    }
    match args[0].as_str() {
        "export" => {
            if args.len() < 2 {
                return Err(err("profile export needs a path"));
            }
            export_profile(&args[1])
        }
        "import" => {
            if args.len() < 2 {
                return Err(err("profile import needs a path"));
            }
            import_profile(&args[1])
        }
        other => Err(err(format!("unknown profile subcommand: {other}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestEnv;
    use std::fs;

    const SAMPLE_PROFILE: &str = r#"{"preset":"full","heroSide":"right","hero":{"kind":"custom","source":"hero.png","focalX":0.5,"focalY":0.4,"zoom":1,"invert":false},"text":{"name":"Nero","tagline":"ASURA"},"vitals":["core","gpu"]}"#;
    const SAMPLE_HERO: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x01, 0x02, 0xff, 0xfe];

    #[test]
    fn test_profile_round_trip() {
        let env = TestEnv::new();
        fs::create_dir_all(profile_dir()).unwrap();
        fs::write(profile_config_path(), SAMPLE_PROFILE).unwrap();
        fs::create_dir_all(profile_hero_dir()).unwrap();
        let hero_path = profile_hero_dir().join("hero.png");
        fs::write(&hero_path, SAMPLE_HERO).unwrap();
        let dst = env.root.join("share.torenprofile");
        export_profile(dst.to_str().unwrap()).unwrap();
        fs::remove_file(profile_config_path()).unwrap();
        fs::remove_file(&hero_path).unwrap();
        import_profile(dst.to_str().unwrap()).unwrap();
        let got = fs::read_to_string(profile_config_path()).unwrap();
        assert_eq!(got, SAMPLE_PROFILE);
        assert_eq!(fs::read(&hero_path).unwrap(), SAMPLE_HERO);
    }

    #[test]
    fn test_profile_import_rejects_garbage() {
        let env = TestEnv::new();
        let garbage = env.root.join("bad.torenprofile");
        fs::write(&garbage, br#"{"profile":{"preset":"full"}}"#).unwrap();
        assert!(import_profile(garbage.to_str().unwrap()).is_err());
        assert!(!profile_config_path().exists());
    }
}
