//! The words of the plugin dialogs per locale (GRADUATION-PLAN D38): native
//! confirmations, file panels and pickers.
//!
//! Every sentence comes from a per-locale JSON file that
//! `pnpm --dir app i18n:menus` generates from `app/src/i18n/dialogText.ts`
//! and the gettext catalogs, embedded at compile time like the menu's
//! (menu_labels.rs). The page supplies none of the words; values (a name, a
//! version, a folder) come from what the shell itself holds.

use std::collections::HashMap;

/// Embedded dialog files. Add a line when a locale ships, as in
/// menu_labels.rs; the app's `nativeMenuParity.test.ts` checks the lists
/// agree.
const DIALOG_LOCALES: &[(&str, &str)] = &[
    ("en", include_str!("../../locales/dialog.en.json")),
    ("de", include_str!("../../locales/dialog.de.json")),
    ("ar", include_str!("../../locales/dialog.ar.json")),
    ("ru", include_str!("../../locales/dialog.ru.json")),
    ("ja", include_str!("../../locales/dialog.ja.json")),
    // Debug aid, as for the menu. Never offered to users.
    (
        "pseudo-LOCALE",
        include_str!("../../locales/dialog.pseudo-LOCALE.json"),
    ),
];

/// One locale's dialog words, with English for any line its file lacks.
pub struct DialogLabels {
    locale: String,
    labels: HashMap<String, String>,
}

fn file_for(locale: &str) -> Option<(&'static str, HashMap<String, String>)> {
    DIALOG_LOCALES
        .iter()
        .find(|(l, _)| l.eq_ignore_ascii_case(locale))
        .map(|(l, json)| (*l, serde_json::from_str(json).unwrap_or_default()))
}

impl DialogLabels {
    /// The words for `locale`; English for a locale with no dialog file.
    pub fn for_locale(locale: &str) -> DialogLabels {
        let mut labels = file_for("en").map(|(_, l)| l).unwrap_or_default();
        let (locale, own) = file_for(locale).unwrap_or(("en", HashMap::new()));
        labels.extend(own);
        DialogLabels {
            locale: locale.to_string(),
            labels,
        }
    }

    /// The line keyed `key`, or the key itself when no file names it.
    pub fn get(&self, key: &str) -> String {
        self.labels
            .get(key)
            .cloned()
            .unwrap_or_else(|| key.to_string())
    }
}

impl plugin_host::Words for DialogLabels {
    fn say(&self, code: &str, args: &[(&str, &str)]) -> String {
        plugin_host::fill(&self.get(code), args)
    }

    fn more(&self, count: usize) -> String {
        let category = plural_category(&self.locale, count);
        let line = self
            .labels
            .get(&format!("summary.more#{category}"))
            .cloned()
            .unwrap_or_else(|| self.get("summary.more#other"));
        line.replace('#', &count.to_string())
    }
}

/// The CLDR plural category of the whole number `n`, for the locales with a
/// dialog file (the others follow English).
fn plural_category(locale: &str, n: usize) -> &'static str {
    let (ten, hundred) = (n % 10, n % 100);
    match locale {
        "ru" if ten == 1 && hundred != 11 => "one",
        "ru" if (2..=4).contains(&ten) && !(12..=14).contains(&hundred) => "few",
        "ru" => "many",
        "ar" => match n {
            0 => "zero",
            1 => "one",
            2 => "two",
            _ if (3..=10).contains(&hundred) => "few",
            _ if hundred >= 11 => "many",
            _ => "other",
        },
        "ja" => "other",
        _ if n == 1 => "one",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_english_file_says_what_the_builders_say() {
        let (_, english) = file_for("en").expect("an English file");
        for (key, line) in english {
            if let Some(builders) = plugin_host::english_template(&key) {
                assert_eq!(line, builders, "{key}");
            }
        }
    }

    #[test]
    fn plural_categories_follow_the_locale() {
        let ru: Vec<_> = [1, 2, 5, 11, 21, 22]
            .map(|n| plural_category("ru", n))
            .into();
        assert_eq!(ru, ["one", "few", "many", "many", "one", "few"]);
        let ar: Vec<_> = [0, 1, 2, 3, 11, 100]
            .map(|n| plural_category("ar", n))
            .into();
        assert_eq!(ar, ["zero", "one", "two", "few", "many", "other"]);
        assert_eq!(plural_category("de", 2), "other");
        assert_eq!(plural_category("ja", 1), "other");
    }
}
