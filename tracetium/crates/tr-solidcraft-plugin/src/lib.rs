//! The SolidCraft plugin of Tracetium: an importer for `.PcbDoc`. SolidCraft runs it in its sandbox when a board file
//! is opened, inserted as a linked component, or read again by Update Links. The work is done by
//! [`tr_mcad::solidcraft`]; this is only the WebAssembly side of it.
//!
//! Build: `tools/mcad/solidcraft_plugin.sh`.
#![cfg(target_arch = "wasm32")]

/// The interface of SolidCraft, generated from `wit/`.
mod bindings {
    // the generated calls into SolidCraft and the exported symbols are unsafe
    #![allow(unsafe_code)]
    wit_bindgen::generate!({ path: "wit", world: "importer-plugin" });
    export!(Importer with_types_in self);
    use super::Importer;
}

use bindings::craft::plugin::types::{FieldFailure, PluginError};
use bindings::craft::plugin::{design, source};
use bindings::exports::craft::plugin::importer::Guest;

/// The most bytes SolidCraft moves in one call.
const CHUNK: usize = 1 << 20;

struct Importer;

impl Guest for Importer {
    fn import_file(
        _entry: String,
        file: source::FileInfo,
        _options: String,
    ) -> Result<String, PluginError> {
        let mut bytes = Vec::new();
        while (bytes.len() as u64) < file.size {
            // "" is the file that is opened
            let chunk = source::read("", bytes.len() as u64, CHUNK as u32)?;
            if chunk.is_empty() {
                break;
            }
            bytes.extend_from_slice(&chunk);
        }
        let made = tr_mcad::solidcraft::board_design(&file.name, &bytes).map_err(|reason| {
            PluginError::InvalidInput(FieldFailure {
                field: "file".into(),
                reason,
            })
        })?;
        for chunk in made.json.as_bytes().chunks(CHUNK) {
            design::write(chunk)?;
        }
        Ok(made.report)
    }
}

/// Reading a board makes no random numbers, and the sandbox has none.
// the symbol `getrandom` asks for has this signature
#[allow(unsafe_code)]
#[no_mangle]
unsafe extern "Rust" fn __getrandom_v03_custom(
    _dest: *mut u8,
    _len: usize,
) -> Result<(), getrandom::Error> {
    Err(getrandom::Error::UNSUPPORTED)
}
