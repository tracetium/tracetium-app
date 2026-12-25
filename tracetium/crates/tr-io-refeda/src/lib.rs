//! # tr-io-refeda – file formats of the reference EDA tool ("RefEDA", D-041 naming)
//!
//! Clean room (D-050): derived only from observing files (record census over the corpus, coordinate checks against
//! connectivity) and public documentation – no GPL/AGPL source was read.
//!
//! * [`project`] – PrjPcb (INI text): document list.
//! * [`records`] – the length-prefixed `|KEY=VALUE|` record stream shared by SchDoc / SchLib / PcbDoc text streams.
//! * [`schdoc`] – SchDoc (OLE compound file, stream `FileHeader`) → [`tr_model::sch::Sheet`].

pub mod blank;
pub mod board_footprint;
mod dimension_words;
mod hole_masks;
mod model_checksum;
mod moved_conductors;
pub mod outjob;
mod own_connect;
pub mod pcbdoc;
mod pcbdoc_dims;
mod pcbdoc_follow;
pub mod pcbgrid;
pub mod pcblib;
pub mod pcbwrite;
mod pcbwrite_connections;
mod pcbwrite_dims;
mod pcbwrite_lists;
mod pcbwrite_nets;
mod pcbwrite_origin;
mod pcbwrite_params;
mod pcbwrite_remove;
mod pcbwrite_rules;
mod pcbwrite_snap;
mod pcbwrite_stats;
mod pcbwrite_templates;
mod polygon_name;
pub mod project;
pub mod project_variants;
pub mod records;
pub mod sample;
pub mod sample_channels;
pub mod sample_dims;
pub mod sample_pads;
pub mod schdoc;
pub mod schlib;
pub mod schlib_build;
pub mod sheetpage;
pub mod smartunion;
pub mod storage;
pub mod temp;
mod unicode_keys;

/// Reader error.
#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Format(String),
    /// An object whose record form is not known from an original file (D-106) – the writer refuses it; callers that
    /// map foreign data (Q-301 library import) report it as a loss instead of failing.
    NotWritable(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "I/O error: {e}"),
            Error::Format(s) => write!(f, "format error: {s}"),
            Error::NotWritable(s) => write!(f, "not writable: {s}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;
