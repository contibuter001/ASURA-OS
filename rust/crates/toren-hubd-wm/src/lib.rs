//! Hub backend view of the compositor: capabilities, the neutral settings store,
//! and the hyprlang/Lua that store is rendered into.

mod act;
mod action;
mod apply;
mod binds;
mod binds_gen;
mod binds_lua;
mod caps;
mod client;
mod cursor;
mod error;
mod legend;
mod live;
mod outputs;
mod paths;
mod plugins;
mod schema;
mod settings;
mod settings_lua;
mod state;
mod state_read;
mod store;

pub use act::{hyprland_caps, run_act};
pub use action::*;
pub use apply::{
    apply_store, clear_generated, generated_files, regenerate_from_store, unhonored, write_generated,
    write_session_env, ApplyReport, Unhonored,
};
pub use binds::{
    catalogue_path, decode_catalogue, display_keys, expand_chord, family_rebind, load_catalogue,
    norm_chord, numpad_aliases, split_chord, BindRow, CatalogBind, BIND_APP, BIND_CUSTOM, BIND_SHELL,
    BIND_WM,
};
pub use binds_gen::{packaged_config_path, render_rebinds};
pub use binds_lua::packaged_binds_lua_path;
pub use caps::{all, Caps, Capability, WORKSPACE_MODEL_DYNAMIC, WORKSPACE_MODEL_FIXED};
pub use client::{compact_json, Client};
pub use cursor::{resolve_cursor_theme, CURSOR_THEME_DEFAULT, CURSOR_THEME_DYNAMIC};
pub use error::{WmError, WmResult, ERR_NO_PROVIDER, ERR_UNSUPPORTED};
pub use live::{
    check_config_errors, config_dir, detect, live_session, providers, Detection, PROVIDER_HYPRLAND,
};
pub use outputs::{
    applied_layout_path, monitors_user_conf_path, write_monitors_user_conf, OutputLayout,
};
pub use paths::{
    desktop_store_path, hypr_config_dir, session_env_path, user_edits_hypr_dir,
};
pub use settings::{
    anim_preset_path, current_anim_preset, gen_settings, gen_settings_lua, is_anim_preset,
    ANIM_PRESETS,
};
pub use settings_lua::keywords_to_lua;
pub use state::{
    Frame, Output, Snapshot, Window, Workspace, FRAME_FOCUS, FRAME_KEYBOARD, FRAME_OUTPUTS,
    FRAME_OVERVIEW, FRAME_READY, FRAME_WINDOWS, FRAME_WORKSPACES,
};
pub use store::{load_store, Overrides};

#[cfg(test)]
mod tests;
