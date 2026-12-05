use std::str::FromStr;

use crate::{
    config::*,
    meal::{self, MealInfo, MealType, SideAlternative, SideInfo, SideType},
};
use lazy_static::lazy_static;
use regex::Regex;
use scraper::{node::Node, *};
use serde::{Deserialize, Serialize};

#[cfg(feature = "json-schema")]
use schemars::{JsonSchema, schema_for};

/// DayData holds data for dishes for a single day.
#[derive(Clone, Default, Serialize, Deserialize)]
#[cfg_attr(debug_assertions, derive(Debug))]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct DayData {
    /// Main dishes array (Klassiker, Vegetarisch, Wok, ...)
    pub main_dishes: Vec<MealInfo>,
    /// Side dishes array (Sättigungsbeilagen/Gemüsebeilagen)
    pub side_dishes: Vec<SideInfo>,
}

lazy_static! {
    static ref ALLERGEN_REGEX: Regex = Regex::from_str(r"\(([A-Z0-9,]*)\)").unwrap();
    static ref SPACE_REGEX: Regex = Regex::from_str(r"\s\s+").unwrap();
    static ref DAY_REGEX: Regex = Regex::from_str(r"msp_day=(\d{4}-\d{2}-\d{2})").unwrap();
    /// Lowercase letter directly followed by a capitalised word, e.g.
    /// `Chicken WingsTomatisierte Penne` (two components glued together).
    static ref GLUE_REGEX: Regex = Regex::from_str(r"(\p{Ll})(\p{Lu}\p{Ll})").unwrap();
    static ref ALT_REGEX: Regex = Regex::from_str(r"\s+(?:oder|or)\s+").unwrap();
    static ref SEL_PLAN: Selector = Selector::parse("section.msp-speiseplan").unwrap();
    static ref SEL_ACTIVE_DAY: Selector = Selector::parse("li.msp-tab--active a").unwrap();
    static ref SEL_DISH: Selector = Selector::parse("li.msp-gericht").unwrap();
    static ref SEL_DISH_CAT: Selector = Selector::parse(".msp-gericht-kategorie").unwrap();
    static ref SEL_DISH_NAME: Selector = Selector::parse(".msp-gericht-name").unwrap();
    static ref SEL_PRICE: Selector = Selector::parse(".msp-preis-student").unwrap();
    static ref SEL_SIDE_GROUP: Selector = Selector::parse(".msp-beilage-gruppe").unwrap();
    static ref SEL_SIDE_LABEL: Selector = Selector::parse(".msp-beilage-label").unwrap();
    static ref SEL_SIDE_VALUES: Selector = Selector::parse(".msp-beilage-werte").unwrap();
}

/// Fetches the menu page of `mensa` for `date` (`YYYY-MM-DD`).
pub async fn get(mensa: &str, date: &str, english: bool) -> anyhow::Result<reqwest::Response> {
    let url = CONFIG.menu_url(mensa, date, english)?;
    log::debug!("GET {url}");

    Ok(reqwest::get(url).await?.error_for_status()?)
}

/// Fetches and scrapes the menu of `mensa` for `date` (`YYYY-MM-DD`).
pub async fn get_day(mensa: &str, date: &str, english: bool) -> anyhow::Result<DayData> {
    let html = get(mensa, date, english).await?.text().await?;
    scrape_page(&html, date).await
}

/// Heuristic to catch as many veg* meals as possible.
pub async fn vegan_detektiv(typ: &MealType, text: &str) -> bool {
    if typ == &MealType::Vegetarisch {
        return true;
    }

    let t = text.to_lowercase();

    t.contains("vegan") || t.contains("vegetarian") || t.contains("vegetarisch")
}

/// Remove all allergen groups and trim extra spaces.
pub fn remove_allergens(text: &str) -> String {
    SPACE_REGEX
        .replace_all(&ALLERGEN_REGEX.replace_all(text, ""), " ")
        .trim()
        .to_string()
}

/// Collect all allergens and retun them in a sorted vector.
/// This is NOT a HashSet since we want it to be sorted and `Ord`.
pub fn collect_allergens(full_text: &str) -> meal::AllergenList {
    (&*ALLERGEN_REGEX, full_text).into()
}

/// Flattens a dish/side text element into a single string.
///
/// Allergen codes (`<sup class="msp-code">`) are rendered as `(A,B,...)` so
/// they can be handled by `remove_allergens`/`collect_allergens`. The site
/// sometimes glues two components together directly after an allergen group
/// (e.g. `Bockwurst <sup>..</sup>Kartoffelsalat`); in that case a `|`
/// separator is inserted. The same goes for components glued together without
/// any separator (see `GLUE_REGEX`). The category label (`<strong>`) is skipped.
fn flatten_text(elem: ElementRef) -> String {
    let mut out = String::new();
    let mut after_sup = false;

    for child in elem.children() {
        match child.value() {
            Node::Text(t) => {
                if after_sup && !t.starts_with(char::is_whitespace) && !t.starts_with('|') {
                    out.push_str(" | ");
                }
                out.push_str(&GLUE_REGEX.replace_all(t, "$1 | $2"));
                after_sup = false;
            }
            Node::Element(e) => {
                let Some(child) = ElementRef::wrap(child) else {
                    continue;
                };
                match e.name() {
                    "strong" => {}
                    "sup" => {
                        out.push_str(&format!(" ({}) ", child.text().collect::<String>().trim()));
                        after_sup = true;
                    }
                    _ => out.push_str(&child.text().collect::<String>()),
                }
            }
            _ => {}
        }
    }

    SPACE_REGEX.replace_all(&out, " ").trim().to_string()
}

/// Scrape a single menu page HTML for `DayData`.
///
/// `date` (`YYYY-MM-DD`) is the day that was requested. If the site has no
/// menu for that day it silently shows the next available day instead; this
/// is detected and an empty `DayData` is returned.
pub async fn scrape_page(html: &str, date: &str) -> anyhow::Result<DayData> {
    let dom = scraper::Html::parse_document(html);

    let plan = dom
        .select(&SEL_PLAN)
        .next()
        .ok_or_else(|| anyhow::anyhow!("could not find menu plan (section.msp-speiseplan) on page"))?;

    let shown_day = plan
        .select(&SEL_ACTIVE_DAY)
        .next()
        .and_then(|a| a.attr("href"))
        .and_then(|href| DAY_REGEX.captures(href))
        .map(|c| c[1].to_string());

    match shown_day {
        Some(ref d) if d == date => {}
        Some(d) => {
            log::warn!("no menu available for {date} (site offered {d} instead)");
            return Ok(DayData::default());
        }
        None => {
            log::warn!("could not determine the day shown on the page; assuming {date}");
        }
    }

    let mut main_dishes = vec![];
    for dish in plan.select(&SEL_DISH) {
        let category = dish
            .select(&SEL_DISH_CAT)
            .next()
            .map(|c| c.text().collect::<String>())
            .unwrap_or_default();
        let typ = MealType::infer(&category);

        let Some(name) = dish.select(&SEL_DISH_NAME).next() else {
            log::warn!("[parse/main] dish without name (category '{category}'), skipping");
            continue;
        };
        let full_text = flatten_text(name);

        let mut parts = full_text
            .split('|')
            .map(remove_allergens)
            .filter(|s| !s.is_empty());
        let text = parts.next().unwrap_or_default();
        let subtext = parts.collect::<Vec<_>>().join(", ");

        let price = dish
            .select(&SEL_PRICE)
            .next()
            .map(|p| p.text().collect::<String>().trim().to_string())
            .unwrap_or_default();

        let veg_class = dish
            .value()
            .classes()
            .any(|c| c == "msp-diet-vegan" || c == "msp-diet-olv");

        main_dishes.push(MealInfo {
            vegan: veg_class || vegan_detektiv(&typ, &full_text).await,
            typ,
            text,
            subtext,
            price,
            allergens: collect_allergens(&full_text),
        });
    }

    let mut side_dishes: Vec<SideInfo> = vec![];
    for group in plan.select(&SEL_SIDE_GROUP) {
        let label = group
            .select(&SEL_SIDE_LABEL)
            .next()
            .map(|l| l.text().collect::<String>())
            .unwrap_or_default();
        let typ = SideType::infer(&label);

        let Some(values) = group.select(&SEL_SIDE_VALUES).next() else {
            log::warn!("[parse/secondary] side group '{label}' without values, skipping");
            continue;
        };

        let side = SideInfo {
            typ,
            alternatives: ALT_REGEX
                .split(&flatten_text(values))
                .map(|s| SideAlternative {
                    text: remove_allergens(s),
                    allergens: collect_allergens(s),
                })
                .filter(|s| !s.text.is_empty())
                .collect(),
        };

        // Sides may be listed once per dish that includes them
        if !side_dishes.contains(&side) {
            side_dishes.push(side);
        }
    }

    Ok(DayData {
        main_dishes,
        side_dishes,
    })
}

impl DayData {
    /// Print json schema for `DayData`
    #[cfg(feature = "json-schema")]
    pub fn schema() -> anyhow::Result<String> {
        let schema = schema_for!(DayData);
        Ok(serde_json::to_string_pretty(&schema)?)
    }

    /// Sorts the dishes (order inherited from `MainInfo`, `SideInfo`)
    pub fn sorted(mut self) -> Self {
        self.main_dishes.sort();
        self.side_dishes.sort();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(day: &str, dishes: &str) -> String {
        format!(
            r#"<html><body><section class="msp-speiseplan">
            <ul class="msp-tab-list"><li class="msp-tab msp-tab--active">
            <a href="/essen/?msp_mensa=3363&#038;msp_day={day}#x">Montag</a></li></ul>
            <div class="msp-plan">{dishes}</div></section></body></html>"#
        )
    }

    const DISHES: &str = r#"
        <li class="msp-gericht msp-diet-schwein"><span class="msp-gericht-name">
          <strong class="msp-gericht-kategorie">Tellergericht mit Fleisch:</strong> Bockwurst <sup class="msp-code">2,3,A1</sup>Kartoffelsalat <sup class="msp-code">J</sup> | Senf <sup class="msp-code">J</sup>
        </span><span class="msp-preis msp-preis-student">2,60 €</span></li>
        <li class="msp-gericht msp-diet-vegan msp-diet-olv"><span class="msp-gericht-name">
          <strong class="msp-gericht-kategorie">Wok vegetarisch:</strong> Wok vegan | Jasminreis
        </span></li>
        <li class="msp-gericht msp-gericht--mit-beilage"><span class="msp-gericht-name">
          <strong class="msp-gericht-kategorie">Klassiker:</strong> Chicken WingsTomatisierte Penne <sup class="msp-code">A,A1</sup>
        </span>
        <div class="msp-beilagen">
          <div class="msp-beilage-gruppe"><span class="msp-beilage-label">Hauptbeilagen:</span>
            <span class="msp-beilage-werte">Pommes Frites oder Spirelli <sup class="msp-code">A,A1</sup></span></div>
          <div class="msp-beilage-gruppe"><span class="msp-beilage-label">Nebenbeilage:</span>
            <span class="msp-beilage-werte">Mais oder Mischsalat</span></div>
        </div></li>"#;

    #[tokio::test]
    async fn parse_day() {
        let day = scrape_page(&page("2026-12-07", DISHES), "2026-12-07")
            .await
            .unwrap();

        let m = &day.main_dishes;
        assert_eq!(m.len(), 3);

        assert_eq!(m[0].typ, MealType::Tellergericht);
        assert_eq!(m[0].text, "Bockwurst");
        assert_eq!(m[0].subtext, "Kartoffelsalat, Senf");
        assert_eq!(m[0].price, "2,60 €");
        assert_eq!(m[0].allergens.to_string(), "2, 3, A1, J");
        assert!(!m[0].vegan);

        assert_eq!(m[1].typ, MealType::Wok);
        assert!(m[1].vegan);

        assert_eq!(m[2].typ, MealType::Klassiker);
        assert_eq!(m[2].text, "Chicken Wings");
        assert_eq!(m[2].subtext, "Tomatisierte Penne");

        let s = &day.side_dishes;
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].typ, SideType::Main);
        assert_eq!(s[0].alternatives.len(), 2);
        assert_eq!(s[0].alternatives[1].text, "Spirelli");
        assert_eq!(s[0].alternatives[1].allergens.to_string(), "A, A1");
        assert_eq!(s[1].typ, SideType::Secondary);
    }

    #[tokio::test]
    async fn fallback_day_is_empty() {
        let day = scrape_page(&page("2026-12-07", DISHES), "2026-12-05")
            .await
            .unwrap();
        assert!(day.main_dishes.is_empty());
        assert!(day.side_dishes.is_empty());
    }

    #[tokio::test]
    async fn missing_plan_is_error() {
        assert!(scrape_page("<html></html>", "2026-12-07").await.is_err());
    }
}
