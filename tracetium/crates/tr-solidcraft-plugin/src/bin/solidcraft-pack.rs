//! `solidcraft-pack <tr_solidcraft_plugin.wasm> <out.zip>`: makes the package SolidCraft installs from the built
//! library. The same input gives the same bytes. The version of the package names its contents (`0.1.0+1a2b3c4d`), so
//! that Tracetium can tell whether SolidCraft has this one; it is also written to `<out.zip>.version`.
#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [module, out] = &args[..] else {
        return Err("usage: solidcraft-pack <tr_solidcraft_plugin.wasm> <out.zip>".into());
    };
    let component = pack::component(&std::fs::read(module)?)?;
    let (zip, version) = pack::zip(&component)?;
    if let Some(dir) = std::path::Path::new(out).parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(out, zip)?;
    std::fs::write(format!("{out}.version"), version)?;
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod pack {
    use std::io::Write;

    type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

    /// Two crates far below (chrono, web-time) assume that WebAssembly runs in a browser and bring descriptions and
    /// imports of its functions. There is no browser in SolidCraft, which refuses a plugin that asks for one. The
    /// descriptions go; a call that is left stops the plugin, which SolidCraft reports as a failed import.
    fn without_browser(module: &[u8]) -> Result<Vec<u8>> {
        let mut m = walrus::Module::from_buffer(module).map_err(|e| e.to_string())?;
        let described: Vec<_> = m
            .exports
            .iter()
            .filter(|e| e.name.starts_with("__wbindgen_"))
            .map(|e| e.id())
            .collect();
        for e in described {
            m.exports.delete(e);
        }
        let browser: Vec<_> = m
            .imports
            .iter()
            .filter(|i| i.module.starts_with("__wbindgen_"))
            .filter_map(|i| match i.kind {
                walrus::ImportKind::Function(f) => Some(f),
                _ => None,
            })
            .collect();
        for f in browser {
            m.replace_imported_func(f, |(body, _)| {
                body.unreachable();
            })
            .map_err(|e| e.to_string())?;
        }
        // the descriptions for the browser glue; the section of the plugin interface has another name
        let glue: Vec<_> = m
            .customs
            .iter()
            .filter(|(_, c)| c.name().starts_with("__wasm_bindgen"))
            .map(|(id, _)| id)
            .collect();
        for id in glue {
            m.customs.delete(id);
        }
        walrus::passes::gc::run(&mut m);
        Ok(m.emit_wasm())
    }

    pub fn component(module: &[u8]) -> Result<Vec<u8>> {
        let bytes = wit_component::ComponentEncoder::default()
            .module(&without_browser(module)?)
            .and_then(|e| e.validate(true).encode())
            .map_err(|e| format!("{e:?}"))?;
        Ok(bytes)
    }

    /// The package and its version.
    pub fn zip(component: &[u8]) -> Result<(Vec<u8>, String)> {
        use sha2::Digest;
        let mut manifest: serde_json::Value =
            serde_json::from_slice(include_bytes!("../../plugin.json"))?;
        let mut hash = sha2::Sha256::new();
        hash.update(manifest.to_string());
        hash.update(component);
        let hash: String = hash.finalize()[..4]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let base = manifest["version"]
            .as_str()
            .ok_or("plugin.json has no version")?;
        let version = format!("{base}+{hash}");
        manifest["version"] = version.clone().into();
        let manifest = serde_json::to_vec_pretty(&manifest)?;
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, bytes) in [
            ("plugin.json", &manifest[..]),
            ("tracetium.wasm", component),
        ] {
            let options = zip::write::SimpleFileOptions::default()
                .last_modified_time(zip::DateTime::default());
            zip.start_file(name, options)?;
            zip.write_all(bytes)?;
        }
        Ok((zip.finish()?.into_inner(), version))
    }
}
