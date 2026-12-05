use std::collections::HashMap;

use lazy_static::lazy_static;
use serde::Deserialize;

use crate::DeEnStr;

const CONFIG_TOML: &str = include_str!("../../res/mensen.toml");

/// Master config for library
#[derive(Deserialize, Clone, Debug)]
pub struct Config {
    /// Holds endpoint configurations
    pub endpoint: Endpoint,
    /// Mensa name -> site-internal mensa ID (differs per language)
    pub mensen: HashMap<String, DeEnStr<u32>>,
}

/// Endpoint configuration
#[derive(Deserialize, Clone, Debug)]
pub struct Endpoint {
    /// Base part of the URL (e.g. `https://example.com`)
    pub host: String,

    /// Endpoint to grab timeplan
    #[allow(dead_code)] // timeplan is to be implemented
    pub timeplan: String,

    /// Menu page endpoint
    pub menu: MenuEndpoint,
}

#[derive(Deserialize, Clone, Debug)]
pub struct MenuEndpoint {
    /// Path of the menu page. Different path for each language.
    pub path: DeEnStr<String>,
}

lazy_static! {
    pub static ref CONFIG: Config = toml::from_str(CONFIG_TOML).unwrap();
}

impl Config {
    /// Builds the full URL of the menu page for `mensa` on `date` (`YYYY-MM-DD`).
    pub fn menu_url(&self, mensa: &str, date: &str, english: bool) -> anyhow::Result<String> {
        let ids = self
            .mensen
            .get(mensa)
            .ok_or_else(|| anyhow::anyhow!("unknown mensa '{mensa}'"))?;
        let (path, id) = if english {
            (&self.endpoint.menu.path.en, ids.en)
        } else {
            (&self.endpoint.menu.path.de, ids.de)
        };

        Ok(format!(
            "{}/{path}?msp_mensa={id}&msp_day={date}",
            self.endpoint.host
        ))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    pub fn parse_cfg() {
        println!("{:#?}", *CONFIG);
    }

    #[test]
    pub fn gen_menu_url() {
        assert_eq!(
            CONFIG.menu_url("academica", "2026-12-07", false).unwrap(),
            "https://www.studierendenwerk-aachen.de/essen/?msp_mensa=3366&msp_day=2026-12-07"
        );
        assert_eq!(
            CONFIG.menu_url("academica", "2026-12-07", true).unwrap(),
            "https://www.studierendenwerk-aachen.de/en/food/?msp_mensa=7085&msp_day=2026-12-07"
        );
        assert!(CONFIG.menu_url("nope", "2026-12-07", false).is_err());
    }
}
