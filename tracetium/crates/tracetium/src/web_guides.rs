//! Reads the texts of the quick guides from the web site (tr_ui::guides). This is the only connection the program makes:
//! when the person opens the guides window, unless they have switched it off there. The request names the file and
//! nothing about the person, the computer or the designs.
use std::sync::Arc;
use std::time::Duration;
use tr_ui::guides;

/// The whole request with its answer; the window shows the built-in guides meanwhile.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The [`guides::Fetcher`] of the program.
pub fn fetch() -> Result<String, String> {
    read(guides::WEB_DATA, ureq::tls::RootCerts::WebPki)
}

/// The answer for the ui-script `tour`: the program's own guides with one changed sentence, without a connection.
pub fn stand_in() -> Result<String, String> {
    Ok(guides::BUILT_IN.replace(STAND_IN.0, STAND_IN.1))
}

/// The changed sentence of [`stand_in`] in the guide "Make the production files".
pub const STAND_IN: (&str, &str) = (
    "The list of parts to buy:",
    "The list of parts to buy, new on the web:",
);

fn read(url: &str, roots: ureq::tls::RootCerts) -> Result<String, String> {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(Arc::new(rustls_rustcrypto::provider()))
        .root_certs(roots)
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(TIMEOUT))
        .user_agent("Tracetium")
        .tls_config(tls)
        .build()
        .into();
    let mut answer = agent.get(url).call().map_err(|e| e.to_string())?;
    answer
        .body_mut()
        .with_config()
        .limit(guides::MAX_BYTES as u64)
        .read_to_string()
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_encrypted_connection_is_made() {
        let e = read(
            "http://localhost:9/guides.json",
            ureq::tls::RootCerts::WebPki,
        )
        .unwrap_err();
        assert!(e.contains("https"), "{e}");
    }

    /// Needs the internet, so it does not run by itself:
    /// `cargo test -p tracetium web_guides -- --ignored`. TR_TEST_CA names a PEM file for a network with its own
    /// certificate authority, TR_TEST_URL another address.
    #[test]
    #[ignore = "needs the internet"]
    fn the_guides_of_the_web_site_are_read() {
        let roots = match std::env::var_os("TR_TEST_CA") {
            Some(file) => {
                let pem = std::fs::read(file).unwrap();
                let certs: Vec<_> = ureq::tls::parse_pem(&pem)
                    .filter_map(|item| match item {
                        Ok(ureq::tls::PemItem::Certificate(c)) => Some(c),
                        _ => None,
                    })
                    .collect();
                ureq::tls::RootCerts::from(certs)
            }
            None => ureq::tls::RootCerts::WebPki,
        };
        match std::env::var("TR_TEST_URL") {
            Ok(url) => println!("{} bytes", read(&url, roots).unwrap().len()),
            Err(_) => {
                let set = guides::parse(&read(guides::WEB_DATA, roots).unwrap()).unwrap();
                assert!(!set.groups.is_empty());
            }
        }
    }
}
