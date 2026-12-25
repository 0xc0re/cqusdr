//! Reads the window frame out of an Enlightenment e16 theme, for the page to
//! dress its windows with. A theme is a stranger's file: everything here is
//! done in memory, within limits, and nothing in it is ever run.
//!
//! The reading of e16's settings follows `themey` (MIT, by the same author).

mod archive;
mod build;
mod config;
mod picture;
mod preprocess;
mod theme;

pub use theme::{Borders, Color, Effect, Part, Picture, Theme, Tile, Title, Widget, tidy_name};

use std::collections::BTreeMap;

/// Why a file can't be used, in words for the owner.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("That is not an Enlightenment theme. Its file name usually ends in .etheme.")]
    NotATheme,
    #[error("That theme is damaged: {0}.")]
    Damaged(&'static str),
    #[error("That theme is too big: {0}.")]
    TooBig(&'static str),
    #[error("That theme has no window frame that can be used here.")]
    NoFrame,
}

#[derive(Debug)]
pub struct Imported {
    pub theme: Theme,
    /// PNG files by the names the theme uses for them.
    pub pictures: BTreeMap<String, Vec<u8>>,
    /// What could not be brought over, in words for the owner.
    pub notes: Vec<String>,
}

/// `file` is the whole .etheme file, and `name` what people will see in the menu.
pub fn import(file: &[u8], name: &str) -> Result<Imported, Error> {
    let archive = archive::Archive::read(file)?;
    let settings = config::Settings::read(&archive)?;
    build::build(&archive, &settings, name)
}
