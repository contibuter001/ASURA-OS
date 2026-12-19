use crate::error::{err, Result};
use crate::util::print_json;
use serde::Serialize;
use toren_hubd_wm::{config_dir, Client, Caps, PROVIDER_HYPRLAND};

#[derive(Serialize)]
struct WmProvider {
    name: String,
    #[serde(rename = "configDir")]
    config_dir: String,
    installed: bool,
    deployed: bool,
    active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    caps: Option<Caps>,
}

pub fn run_wm(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(err("wm needs list|preview"));
    }
    match args[0].as_str() {
        "list" => wm_list(),
        "preview" => {
            if args.len() < 2 {
                return Err(err("wm preview needs a name"));
            }
            Err(err(format!(
                "unknown compositor {:?}: Toren runs {PROVIDER_HYPRLAND} only",
                args[1]
            )))
        }
        _ => Err(err("wm needs list|preview")),
    }
}

fn wm_list() -> Result<()> {
    let mut row = WmProvider {
        name: PROVIDER_HYPRLAND.into(),
        config_dir: config_dir(PROVIDER_HYPRLAND),
        installed: true,
        deployed: true,
        active: true,
        caps: None,
    };
    if let Ok(caps) = Client::open_named(PROVIDER_HYPRLAND).caps() {
        row.caps = Some(caps);
    }
    print_json(&vec![row])
}
