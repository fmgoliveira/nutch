//! What the keyboard layout widget and popup show for a layout. Pure.
//!
//! A layout is labelled by its language's country code ("GB"), but two
//! layouts of one language (English (United Kingdom) with a UK keyboard and
//! with a US-International one) then look the same. Where codes clash, the
//! keyboard's name is shortened instead ("UK", "INTL"); the config can name
//! any keyboard itself.

use std::collections::{BTreeMap, HashMap};

use crate::store::Layout;

/// Words with a customary short form.
const SHORT_WORDS: [(&str, &str); 4] = [
    ("international", "INTL"),
    ("extended", "EXT"),
    ("standard", "STD"),
    ("legacy", "LEG"),
];

/// A short form of a keyboard layout's name, as Windows names it:
/// "United Kingdom" → "UK", "United States-International" → "INTL",
/// "Dvorak" → "DVO". A variant after a hyphen is what tells the layout apart,
/// so it is used alone.
pub fn short(keyboard: &str) -> String {
    let part = keyboard.rsplit('-').next().unwrap_or(keyboard).trim();
    let words: Vec<&str> = part
        .split(|c: char| c.is_whitespace() || c == '(' || c == ')')
        .filter(|word| !word.is_empty())
        .collect();
    match words.as_slice() {
        [] => String::new(),
        [word] => {
            let lower = word.to_lowercase();
            SHORT_WORDS
                .iter()
                .find(|(long, _)| *long == lower)
                .map_or_else(
                    || word.chars().take(3).collect::<String>().to_uppercase(),
                    |(_, s)| (*s).to_owned(),
                )
        }
        words => words
            .iter()
            .filter_map(|word| word.chars().next())
            .take(4)
            .collect::<String>()
            .to_uppercase(),
    }
}

/// Sets each layout's `code`: the config's label for its keyboard if it has
/// one; else, with `auto`, where two layouts share a country code, the short
/// form of the keyboard's name; else the country code as it is.
pub fn label(layouts: &mut [Layout], labels: &BTreeMap<String, String>, auto: bool) {
    let mut count: HashMap<String, usize> = HashMap::new();
    for layout in layouts.iter() {
        *count.entry(layout.code.clone()).or_default() += 1;
    }
    for layout in layouts.iter_mut() {
        if let Some(label) = labels.get(&layout.keyboard) {
            layout.code.clone_from(label);
        } else if auto && count.get(&layout.code).is_some_and(|&n| n > 1) {
            let short = short(&layout.keyboard);
            if !short.is_empty() {
                layout.code = short;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(code: &str, keyboard: &str) -> Layout {
        Layout {
            handle: 0,
            code: code.to_owned(),
            name: String::new(),
            keyboard: keyboard.to_owned(),
        }
    }

    #[test]
    fn short_forms() {
        assert_eq!(short("United Kingdom"), "UK");
        assert_eq!(short("United States-International"), "INTL");
        assert_eq!(short("US"), "US");
        assert_eq!(short("Portuguese"), "POR");
        assert_eq!(short("Canadian Multilingual Standard"), "CMS");
        assert_eq!(short("United States-Dvorak"), "DVO");
        assert_eq!(short(""), "");
    }

    #[test]
    fn only_clashing_codes_change() {
        let mut layouts = vec![
            layout("GB", "United Kingdom"),
            layout("GB", "United States-International"),
            layout("PT", "Portuguese"),
        ];
        label(&mut layouts, &BTreeMap::new(), true);
        let codes: Vec<_> = layouts.iter().map(|l| l.code.as_str()).collect();
        assert_eq!(codes, ["UK", "INTL", "PT"]);
    }

    #[test]
    fn without_auto_labels_codes_stay() {
        let mut layouts = vec![
            layout("GB", "United Kingdom"),
            layout("GB", "United States-International"),
        ];
        label(&mut layouts, &BTreeMap::new(), false);
        let codes: Vec<_> = layouts.iter().map(|l| l.code.as_str()).collect();
        assert_eq!(codes, ["GB", "GB"]);
        // Labels set in the config still apply.
        let mut layouts = vec![
            layout("GB", "United Kingdom"),
            layout("GB", "United States-International"),
        ];
        let labels =
            BTreeMap::from([("United States-International".to_owned(), "INTL".to_owned())]);
        label(&mut layouts, &labels, false);
        let codes: Vec<_> = layouts.iter().map(|l| l.code.as_str()).collect();
        assert_eq!(codes, ["GB", "INTL"]);
    }

    #[test]
    fn the_config_wins() {
        let mut layouts = vec![layout("GB", "United Kingdom"), layout("PT", "Portuguese")];
        let labels = BTreeMap::from([("Portuguese".to_owned(), "PT-PT".to_owned())]);
        label(&mut layouts, &labels, true);
        let codes: Vec<_> = layouts.iter().map(|l| l.code.as_str()).collect();
        assert_eq!(codes, ["GB", "PT-PT"]);
    }
}
