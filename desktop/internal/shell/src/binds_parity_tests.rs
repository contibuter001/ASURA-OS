use crate::binds::{
    compare_binds, load_catalogue, parse_binds, read_compositor_config,
};
use crate::path::join;
use crate::testutil::repo_root;
use std::collections::HashMap;

#[test]
fn binds_parity_between_hyprlang_and_lua() {
    let root = repo_root();
    let conf_path = join(&[&root, "session/hyprland/hyprland.conf"]);
    let lua_path = join(&[&root, "session/hyprland/hyprland.lua"]);
    let cat_path = join(&[&root, "session/binds.json"]);

    let cat = load_catalogue(&cat_path).expect("LoadCatalogue");

    let conf_body = read_compositor_config(&conf_path).expect("readCompositorConfig(conf)");
    let lua_body = read_compositor_config(&lua_path).expect("readCompositorConfig(lua)");

    let conf_binds = parse_binds(&conf_body);
    let lua_binds = parse_binds(&lua_body);

    if conf_binds.is_empty() {
        panic!("confBinds is empty");
    }
    if lua_binds.is_empty() {
        panic!("luaBinds is empty");
    }

    if conf_binds.len() != lua_binds.len() {
        panic!(
            "bind count mismatch: conf has {}, lua has {}",
            conf_binds.len(),
            lua_binds.len()
        );
    }

    let mut conf_map: HashMap<String, &crate::binds::CompositorBind> = HashMap::new();
    for bind in &conf_binds {
        let mut key = bind.chord.clone();
        if bind.is_release() {
            key.push_str("@release");
        }
        conf_map.insert(key, bind);
    }

    let mut errors = Vec::new();
    for lua_bind in &lua_binds {
        let mut key = lua_bind.chord.clone();
        if lua_bind.is_release() {
            key.push_str("@release");
        }
        let Some(conf_bind) = conf_map.get(&key) else {
            errors.push(format!(
                "lua binds chord {:?} (release={}) not found in conf",
                lua_bind.chord,
                lua_bind.is_release()
            ));
            continue;
        };
        let (lua_action, lua_arg) = lua_bind.action();
        let (conf_action, conf_arg) = conf_bind.action();
        if lua_action != conf_action || lua_arg != conf_arg {
            errors.push(format!(
                "chord {:?} action mismatch: lua has ({:?}, {:?}), conf has ({:?}, {:?})",
                lua_bind.chord, lua_action, lua_arg, conf_action, conf_arg
            ));
        }
    }
    if !errors.is_empty() {
        panic!("{}", errors.join("\n"));
    }

    let findings_conf = compare_binds(&cat, &cat_path, &conf_path, &conf_body);
    if !findings_conf.is_empty() {
        let messages: Vec<String> = findings_conf
            .iter()
            .map(|finding| format!("conf finding: {}: {}", finding.path, finding.detail))
            .collect();
        panic!("{}", messages.join("\n"));
    }

    let findings_lua = compare_binds(&cat, &cat_path, &lua_path, &lua_body);
    if !findings_lua.is_empty() {
        let messages: Vec<String> = findings_lua
            .iter()
            .map(|finding| format!("lua finding: {}: {}", finding.path, finding.detail))
            .collect();
        panic!("{}", messages.join("\n"));
    }
}
