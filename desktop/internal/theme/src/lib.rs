//! Theme extraction and Material role generation for Toren.

pub mod render;
pub mod scheme;
pub mod theme;

pub use render::{render, Rendered, MARKER};
pub use scheme::{check_roles, generate, scheme_names, shell_colors, Options, Scheme, DEFAULT_SCHEME};
pub use theme::{
    contrast, extract, load, relative_luminance, write, Colour, Palette, MINIMUM_CONTRAST,
};
