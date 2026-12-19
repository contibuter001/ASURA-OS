// Actions are semantic ("close this window"), not a dispatcher passthrough.

use crate::caps::*;

pub type Action = &'static str;

pub const ACTION_WINDOW_FOCUS: Action = "window.focus";
pub const ACTION_WINDOW_CLOSE: Action = "window.close";
pub const ACTION_WINDOW_FULLSCREEN: Action = "window.fullscreen";
pub const ACTION_WINDOW_FLOAT: Action = "window.float";
pub const ACTION_WINDOW_MOVE_TO_WORKSPACE: Action = "window.moveToWorkspace";
pub const ACTION_WINDOW_SUMMON: Action = "window.summon";
pub const ACTION_APP_FOCUS: Action = "app.focus";
pub const ACTION_WORKSPACE_FOCUS: Action = "workspace.focus";
pub const ACTION_WORKSPACE_CYCLE: Action = "workspace.cycle";
pub const ACTION_WORKSPACE_MOVE_TO_OUTPUT: Action = "workspace.moveToOutput";
pub const ACTION_WORKSPACE_TOGGLE_SPECIAL: Action = "workspace.toggleSpecial";
pub const ACTION_SESSION_EXIT: Action = "session.exit";
pub const ACTION_OUTPUT_POWER: Action = "output.power";
pub const ACTION_KEYBOARD_CYCLE_LAYOUT: Action = "keyboard.cycleLayout";
pub const ACTION_SUBMAP_ENTER: Action = "submap.enter";
pub const ACTION_SUBMAP_RESET: Action = "submap.reset";
pub const ACTION_OVERVIEW_TOGGLE: Action = "overview.toggle";
pub const ACTION_CONFIG_RELOAD: Action = "config.reload";
pub const ACTION_CONFIG_AUTORELOAD: Action = "config.autoreload";
pub const ACTION_CURSOR_SET: Action = "cursor.set";
pub const ACTION_CURSOR_REASSERT: Action = "cursor.reassert";
pub const ACTION_SCREEN_SHADER: Action = "decoration.screenShader";
pub const ACTION_FOCUS_FOLLOWS_MOUSE: Action = "input.focusFollowsMouse";
pub const ACTION_WORKSPACE_LAYOUT: Action = "workspace.layout";
pub const ACTION_BORDER_COLORS: Action = "decoration.borderColors";
pub const ACTION_GAME_MODE: Action = "decoration.gameMode";
pub const ACTION_NIGHT_LIGHT_ON: Action = "nightlight.on";
pub const ACTION_NIGHT_LIGHT_OFF: Action = "nightlight.off";
pub const ACTION_INPUT_TOUCHPAD: Action = "input.touchpad";
pub const ACTION_OUTPUT_CYCLE: Action = "output.cycle";
pub const ACTION_OUTPUT_ENABLE: Action = "output.enable";

/// Capability an action needs. Focusing and closing a window ride
/// foreign-toplevel and need nothing.
pub fn action_capability(a: &str) -> Capability {
    match a {
        ACTION_WINDOW_FLOAT => CAP_WINDOW_FLOAT,
        ACTION_WINDOW_MOVE_TO_WORKSPACE
        | ACTION_WINDOW_SUMMON
        | ACTION_WORKSPACE_FOCUS
        | ACTION_WORKSPACE_CYCLE => CAP_WORKSPACES,
        ACTION_WORKSPACE_MOVE_TO_OUTPUT => CAP_WORKSPACE_MOVE_TO_OUTPUT,
        ACTION_WORKSPACE_TOGGLE_SPECIAL => CAP_SPECIAL_WORKSPACE,
        ACTION_SESSION_EXIT => CAP_SESSION_EXIT,
        ACTION_OUTPUT_POWER => CAP_OUTPUT_POWER,
        ACTION_KEYBOARD_CYCLE_LAYOUT => CAP_KEYBOARD_LAYOUT_SWITCH,
        ACTION_SUBMAP_ENTER | ACTION_SUBMAP_RESET => CAP_SUBMAP,
        ACTION_OVERVIEW_TOGGLE => CAP_NATIVE_OVERVIEW,
        ACTION_CONFIG_RELOAD | ACTION_CONFIG_AUTORELOAD => CAP_CONFIG_RELOAD,
        ACTION_CURSOR_SET => CAP_CURSOR_SET,
        ACTION_BORDER_COLORS => CAP_PALETTE_BORDER,
        ACTION_FOCUS_FOLLOWS_MOUSE | ACTION_GAME_MODE => CAP_LIVE_CONFIG_EVAL,
        ACTION_SCREEN_SHADER => CAP_SCREEN_SHADER,
        ACTION_WORKSPACE_LAYOUT => CAP_TILED_LAYOUT,
        ACTION_NIGHT_LIGHT_ON | ACTION_NIGHT_LIGHT_OFF => CAP_NIGHT_LIGHT,
        ACTION_INPUT_TOUCHPAD => CAP_TOUCHPAD_TOGGLE,
        ACTION_OUTPUT_CYCLE | ACTION_OUTPUT_ENABLE => CAP_MONITOR_CONFIG,
        _ => "",
    }
}
