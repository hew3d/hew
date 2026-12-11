//! The typed contribution points (`actions`, `toolbars`, `menus`,
//! `windows`, `exportFormats`, `importFormats`): their element shapes and
//! the checks [`crate::parse`] makes on them (docs/agents/PLUGINS.md
//! "Manifest").

use crate::{
    Contributes, LocalizableString, MAX_ACTIONS, MAX_DESCRIPTION_LEN, MAX_FORMAT_EXTENSIONS,
    MAX_FORMATS, MAX_MENU_ENTRIES, MAX_NAME_LEN, MAX_PRINT_OPTIONS, MAX_PRINT_PAGES, MAX_SHEETS,
    MAX_TOOLBAR_ITEMS, MAX_TOOLBARS, MAX_WINDOWS, ManifestError, WINDOW_MAX_SIDE, WINDOW_MIN_SIDE,
    package_path_ok, when,
};
use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;

/// The menus `contributes.menus` may add to.
pub const MENU_ROOTS: &[&str] = &[
    "file",
    "edit",
    "object",
    "view",
    "draw",
    "tools",
    "camera",
    "window",
    "help",
    "plugin",
    "context",
    "dock",
    "shop.document",
    "shop.settings",
];

/// File extensions no format may name, lowercase without the dot: what a
/// system may run, open as a program or follow as a shortcut. A host
/// checking a chosen file's name uses this list too (the app's
/// `fileRules.ts` mirrors it, and a test there holds the two equal).
pub const EXECUTABLE_EXTENSIONS: &[&str] = &[
    "exe", "bat", "cmd", "com", "scr", "msi", "msp", "ps1", "psm1", "sh", "bash", "zsh", "app",
    "command", "jar", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "pif", "cpl", "msc", "reg",
    "scf", "url", "lnk", "dll", "dylib", "so", "terminal", "tool", "pkg", "desktop",
];

/// The menu entry, or submenu item, that draws a separator.
pub const MENU_SEPARATOR: &str = "-";

/// A toolbar or menu item that names a tool starts with this.
const TOOL_ITEM_PREFIX: &str = "tool:";

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionContribution {
    pub id: String,
    pub label: LocalizableString,
    #[serde(default)]
    pub description: Option<LocalizableString>,
    #[serde(default)]
    pub icon: Option<ActionIcon>,
    /// A local command id, or `ui.open:<window id>`,
    /// `tool.activate:<tool id>` or `tool.toggle:<tool id>`.
    pub command: String,
    /// The command's params, or the window's for `ui.open:`.
    #[serde(default)]
    pub args: serde_json::Map<String, serde_json::Value>,
    #[serde(default)]
    pub when: Option<String>,
}

/// One icon, or one for each theme, as package paths.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(untagged)]
pub enum ActionIcon {
    Single(String),
    Themed(ThemedIcon),
}

impl ActionIcon {
    /// The icon files it names, `light` before `dark`.
    pub fn paths(&self) -> Vec<&str> {
        match self {
            ActionIcon::Single(path) => vec![path],
            ActionIcon::Themed(icon) => vec![&icon.light, &icon.dark],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemedIcon {
    pub light: String,
    pub dark: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolbarContribution {
    pub id: String,
    pub label: LocalizableString,
    /// Action ids and `tool:<tool id>` references.
    pub items: Vec<String>,
}

/// One entry of a menu list: an item (an action id, a `tool:` reference,
/// or [`MENU_SEPARATOR`]), or a submenu.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(untagged)]
pub enum MenuEntry {
    Item(String),
    Submenu(Submenu),
}

/// A submenu: one level deep, its items as for [`MenuEntry::Item`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Submenu {
    pub submenu: LocalizableString,
    pub items: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowContribution {
    pub id: String,
    pub title: LocalizableString,
    /// A package path.
    pub html: String,
    /// `[width, height]`.
    #[serde(default, deserialize_with = "window_size")]
    pub min: Option<[u32; 2]>,
    /// `[width, height]`; see [`crate::DEFAULT_WINDOW_SIZE`].
    #[serde(default, deserialize_with = "window_size")]
    pub default: Option<[u32; 2]>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportFormat {
    pub id: String,
    pub label: LocalizableString,
    pub extension: String,
    #[serde(default)]
    pub command: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportFormat {
    pub id: String,
    pub label: LocalizableString,
    pub extensions: Vec<String>,
    #[serde(default)]
    pub command: Option<String>,
}

/// Where a plugin's print page draws.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrintArea {
    /// Inside the drawing area of the page.
    #[default]
    Drawing,
    /// On the whole paper.
    Paper,
}

/// The paper orientation a print page set asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrintOrientation {
    Portrait,
    Landscape,
}

/// `contributes.printPages`: pages a plugin adds to a print set.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrintPageContribution {
    pub id: String,
    pub label: LocalizableString,
    /// A local command id: how many pages the set has.
    pub count: String,
    /// A local command id: draws one page.
    pub page: String,
    #[serde(default)]
    pub area: PrintArea,
    /// Only when `area` is [`PrintArea::Paper`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<PrintOrientation>,
    #[serde(default, deserialize_with = "objects")]
    pub options: Vec<OptionField>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OptionKind {
    Check,
    Text,
    Number,
    Length,
    Select,
}

/// One option of a print page. A shape of its own: the label and the
/// choices are translatable, and the saved value is not.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptionField {
    pub id: String,
    pub kind: OptionKind,
    pub label: LocalizableString,
    #[serde(default)]
    pub default: Option<serde_json::Value>,
    /// `number` and `length` (meters).
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    /// Greater than zero.
    #[serde(default)]
    pub step: Option<f64>,
    /// `select` only: 1 to [`MAX_OPTION_CHOICES`].
    #[serde(default, deserialize_with = "objects")]
    pub choices: Vec<OptionChoice>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptionChoice {
    /// The saved value, 1 to 64 characters.
    pub value: String,
    pub label: LocalizableString,
    /// Narrower bounds this choice puts on other options of the set, by
    /// option id.
    #[serde(
        default,
        deserialize_with = "option_limits",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub limits: BTreeMap<String, OptionLimit>,
}

/// The bounds a choice puts on a `number` or `length` (meters) option: at
/// least one of the two.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptionLimit {
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
}

/// `contributes.sheets`: a list a plugin adds to Shop Mode.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheetContribution {
    pub id: String,
    pub title: LocalizableString,
    /// A local command id: the rows.
    pub rows: String,
    /// A local command id: a tap on a row.
    #[serde(default, rename = "onRow")]
    pub on_row: Option<String>,
}

/// Most choices in one `select` option.
pub const MAX_OPTION_CHOICES: usize = 32;
/// Longest text default, and longest choice value, in characters.
const MAX_OPTION_TEXT: usize = 1024;
const MAX_CHOICE_VALUE: usize = 64;

/// A `T` that is written as a JSON object. A derived struct would also
/// read an array, field by field in order.
struct Object<T>(T);

impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for Object<T> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Visitor<T>(PhantomData<T>);
        impl<'de, T: serde::Deserialize<'de>> serde::de::Visitor<'de> for Visitor<T> {
            type Value = Object<T>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                map: A,
            ) -> Result<Self::Value, A::Error> {
                T::deserialize(serde::de::value::MapAccessDeserializer::new(map)).map(Object)
            }
        }
        d.deserialize_map(Visitor(PhantomData))
    }
}

/// A list whose entries are each written as an object.
pub(crate) fn objects<'de, T, D>(d: D) -> Result<Vec<T>, D::Error>
where
    T: serde::Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    let list = <Vec<Object<T>> as serde::Deserialize>::deserialize(d)?;
    Ok(list.into_iter().map(|o| o.0).collect())
}

/// A window size. A side too large for the field is held at its largest
/// value, so that it is refused as a size out of range
/// (`window_size_invalid`) and not as a malformed manifest.
fn window_size<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<[u32; 2]>, D::Error> {
    let size = <Option<[u64; 2]> as serde::Deserialize>::deserialize(d)?;
    Ok(size.map(|sides| sides.map(|side| u32::try_from(side).unwrap_or(u32::MAX))))
}

/// An object as a map, with a key written twice refused (a map reader
/// otherwise keeps the last).
pub(crate) fn distinct_keys<'de, V, D>(d: D) -> Result<BTreeMap<String, V>, D::Error>
where
    V: serde::Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    struct Visitor<V>(PhantomData<V>);
    impl<'de, V: serde::Deserialize<'de>> serde::de::Visitor<'de> for Visitor<V> {
        type Value = BTreeMap<String, V>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an object")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut out = BTreeMap::new();
            while let Some((key, value)) = map.next_entry::<String, V>()? {
                if out.contains_key(&key) {
                    return Err(serde::de::Error::custom(format!("duplicate key `{key}`")));
                }
                out.insert(key, value);
            }
            Ok(out)
        }
    }
    d.deserialize_map(Visitor(PhantomData))
}

/// A choice's `limits`: no key twice, each entry written as an object.
fn option_limits<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, OptionLimit>, D::Error> {
    let map = distinct_keys::<Object<OptionLimit>, D>(d)?;
    Ok(map.into_iter().map(|(key, o)| (key, o.0)).collect())
}

/// [`distinct_keys`] as a type.
pub(crate) struct DistinctKeys(pub BTreeMap<String, serde_json::Value>);

impl<'de> serde::Deserialize<'de> for DistinctKeys {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        distinct_keys(d).map(DistinctKeys)
    }
}

// The shapes that are a string or an object are read by hand, so that
// every defect in one, an unknown key or a repeated one included, is
// `manifest_malformed` and an array is not read as the object. The object
// is read from the text itself: through a `serde_json::Value` a repeated
// key would be lost.

pub(crate) fn string_or_object<'de, T, D>(d: D, wanted: &str) -> Result<Result<String, T>, D::Error>
where
    T: serde::Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    struct Visitor<'w, T>(&'w str, PhantomData<T>);
    impl<'de, T: serde::Deserialize<'de>> serde::de::Visitor<'de> for Visitor<'_, T> {
        type Value = Result<String, T>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(self.0)
        }
        fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<Self::Value, E> {
            Ok(Ok(text.to_string()))
        }
        fn visit_string<E: serde::de::Error>(self, text: String) -> Result<Self::Value, E> {
            Ok(Ok(text))
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
            T::deserialize(serde::de::value::MapAccessDeserializer::new(map))
                .map(Err)
                .map_err(|e| serde::de::Error::custom(format!("expected {}: {e}", self.0)))
        }
    }
    d.deserialize_any(Visitor(wanted, PhantomData))
}

impl<'de> serde::Deserialize<'de> for ActionIcon {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let wanted = "an icon path, or { \"light\": path, \"dark\": path }";
        Ok(match string_or_object(d, wanted)? {
            Ok(path) => ActionIcon::Single(path),
            Err(themed) => ActionIcon::Themed(themed),
        })
    }
}

impl<'de> serde::Deserialize<'de> for MenuEntry {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let wanted = "a menu item, or { \"submenu\": label, \"items\": [item, ...] }";
        Ok(match string_or_object(d, wanted)? {
            Ok(item) => MenuEntry::Item(item),
            Err(submenu) => MenuEntry::Submenu(submenu),
        })
    }
}

/// A contribution id, `[a-z0-9][a-z0-9-]{0,63}`: the id of an action,
/// toolbar, window or format, and a tool id in a reference.
pub fn contribution_id_ok(id: &str) -> bool {
    let bytes = id.as_bytes();
    (1..=64).contains(&bytes.len())
        && bytes[0] != b'-'
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

fn check_id(point: &str, id: &str) -> Result<(), ManifestError> {
    if contribution_id_ok(id) {
        return Ok(());
    }
    Err(ManifestError::InvalidContributionId {
        point: point.to_string(),
        id: id.to_string(),
    })
}

fn check_count(point: &str, count: usize, limit: usize) -> Result<(), ManifestError> {
    if count <= limit {
        return Ok(());
    }
    Err(ManifestError::TooManyContributions {
        point: point.to_string(),
        count,
        limit,
    })
}

/// A list's ids: every grammar, then a repeat, then how many there are.
fn check_ids<'a>(
    point: &str,
    ids: impl Iterator<Item = &'a str> + Clone,
    limit: usize,
) -> Result<(), ManifestError> {
    for id in ids.clone() {
        check_id(point, id)?;
    }
    let mut seen = BTreeSet::new();
    for id in ids.clone() {
        if !seen.insert(id) {
            return Err(ManifestError::DuplicateContribution {
                point: point.to_string(),
                id: id.to_string(),
            });
        }
    }
    check_count(point, ids.count(), limit)
}

/// A text under `contributes`: a catalog key (its length is judged after
/// the plugin's catalog resolves it), or 1 to `limit` characters in every
/// language.
fn check_text(field: &str, text: &LocalizableString, limit: usize) -> Result<(), ManifestError> {
    let fits = |s: &String| (1..=limit).contains(&s.chars().count());
    let ok = match text {
        LocalizableString::Plain(s) => fits(s),
        LocalizableString::ByLocale(map) => map.values().all(fits),
        LocalizableString::Key { .. } => true,
    };
    if ok {
        return Ok(());
    }
    Err(ManifestError::TextTooLong {
        field: field.to_string(),
        limit,
    })
}

fn check_path(path: &str) -> Result<(), ManifestError> {
    if package_path_ok(path, false) {
        return Ok(());
    }
    Err(ManifestError::InvalidPath(path.to_string()))
}

/// The ids a `command` or an item may name.
struct Declared<'a> {
    commands: BTreeSet<&'a str>,
    actions: BTreeSet<&'a str>,
    windows: BTreeSet<&'a str>,
}

impl Declared<'_> {
    fn command(&self, point: &str, target: &str) -> Result<(), ManifestError> {
        if self.commands.contains(target) {
            return Ok(());
        }
        Err(unknown_target(point, target))
    }

    /// An action's `command`: a declared command, or a verb and its
    /// target.
    fn action_target(&self, point: &str, command: &str) -> Result<(), ManifestError> {
        match command.split_once(':') {
            None => self.command(point, command),
            Some(("ui.open", window)) if self.windows.contains(window) => Ok(()),
            // Tools are not typed yet, so only the id's form is checked.
            Some(("tool.activate" | "tool.toggle", tool)) => check_id(point, tool),
            Some(_) => Err(unknown_target(point, command)),
        }
    }

    /// A toolbar or menu item that is not a separator.
    fn item(&self, point: &str, item: &str) -> Result<(), ManifestError> {
        if let Some(tool) = item.strip_prefix(TOOL_ITEM_PREFIX) {
            return check_id(point, tool);
        }
        if self.actions.contains(item) {
            return Ok(());
        }
        Err(ManifestError::UnknownItem {
            point: point.to_string(),
            item: item.to_string(),
        })
    }

    fn menu_item(&self, point: &str, item: &str) -> Result<(), ManifestError> {
        if item == MENU_SEPARATOR {
            return Ok(());
        }
        self.item(point, item)
    }
}

fn unknown_target(point: &str, target: &str) -> ManifestError {
    ManifestError::UnknownTarget {
        point: point.to_string(),
        target: target.to_string(),
    }
}

/// A menu list may not start or end with a separator, or hold two in a
/// row. `separators` says, entry by entry, whether it is one.
fn check_separators(
    list: &str,
    separators: impl Iterator<Item = bool>,
) -> Result<(), ManifestError> {
    let misplaced = || ManifestError::MenuSeparatorMisplaced(list.to_string());
    // Starting as if after a separator refuses a leading one.
    let mut after_separator = true;
    let mut any = false;
    for separator in separators {
        if separator && after_separator {
            return Err(misplaced());
        }
        after_separator = separator;
        any = true;
    }
    if any && after_separator {
        return Err(misplaced());
    }
    Ok(())
}

/// Steps 11 to 19 of [`crate::parse`].
pub(crate) fn validate(contributes: &Contributes) -> Result<(), ManifestError> {
    // 11
    let declared = Declared {
        commands: contributes.commands.iter().map(|c| c.id.as_str()).collect(),
        actions: contributes.actions.iter().map(|a| a.id.as_str()).collect(),
        windows: contributes.windows.iter().map(|w| w.id.as_str()).collect(),
    };
    validate_actions(&contributes.actions, &declared)?; // 12
    validate_toolbars(&contributes.toolbars, &declared)?; // 13
    validate_menus(contributes, &declared)?; // 14
    validate_windows(&contributes.windows)?; // 15
    validate_export_formats(&contributes.export_formats, &declared)?; // 16
    validate_import_formats(&contributes.import_formats, &declared)?; // 17
    validate_print_pages(&contributes.print_pages, &declared)?; // 18
    validate_sheets(&contributes.sheets, &declared) // 19
}

fn validate_actions(
    actions: &[ActionContribution],
    declared: &Declared<'_>,
) -> Result<(), ManifestError> {
    check_ids(
        "actions",
        actions.iter().map(|a| a.id.as_str()),
        MAX_ACTIONS,
    )?;
    for action in actions {
        let id = &action.id;
        check_text(
            &format!("the label of action \"{id}\""),
            &action.label,
            MAX_NAME_LEN,
        )?;
        if let Some(description) = &action.description {
            check_text(
                &format!("the description of action \"{id}\""),
                description,
                MAX_DESCRIPTION_LEN,
            )?;
        }
        for path in action.icon.iter().flat_map(ActionIcon::paths) {
            check_path(path)?;
            if !path.ends_with(".svg") {
                return Err(ManifestError::IconNotSvg(path.to_string()));
            }
        }
        declared.action_target(&format!("action \"{id}\""), &action.command)?;
        if let Some(clause) = &action.when {
            when::check(clause).map_err(|why| ManifestError::WhenInvalid {
                action: id.clone(),
                why,
            })?;
        }
    }
    Ok(())
}

fn validate_toolbars(
    toolbars: &[ToolbarContribution],
    declared: &Declared<'_>,
) -> Result<(), ManifestError> {
    check_ids(
        "toolbars",
        toolbars.iter().map(|t| t.id.as_str()),
        MAX_TOOLBARS,
    )?;
    for toolbar in toolbars {
        let point = format!("toolbar \"{}\"", toolbar.id);
        check_text(
            &format!("the label of {point}"),
            &toolbar.label,
            MAX_NAME_LEN,
        )?;
        check_count(&point, toolbar.items.len(), MAX_TOOLBAR_ITEMS)?;
        for item in &toolbar.items {
            declared.item(&point, item)?;
        }
    }
    Ok(())
}

fn validate_menus(contributes: &Contributes, declared: &Declared<'_>) -> Result<(), ManifestError> {
    for root in contributes.menus.keys() {
        if !MENU_ROOTS.contains(&root.as_str()) {
            return Err(ManifestError::UnknownMenuRoot(root.clone()));
        }
    }
    for (root, entries) in &contributes.menus {
        let point = format!("menu \"{root}\"");
        check_count(&point, entries.len(), MAX_MENU_ENTRIES)?;
        for entry in entries {
            match entry {
                MenuEntry::Item(item) => declared.menu_item(&point, item)?,
                MenuEntry::Submenu(submenu) => {
                    let field = format!("a submenu label in {point}");
                    check_text(&field, &submenu.submenu, MAX_NAME_LEN)?;
                    let inner = format!("a submenu of {point}");
                    check_count(&inner, submenu.items.len(), MAX_MENU_ENTRIES)?;
                    for item in &submenu.items {
                        declared.menu_item(&inner, item)?;
                    }
                    check_separators(&inner, submenu.items.iter().map(|i| i == MENU_SEPARATOR))?;
                }
            }
        }
        check_separators(
            &point,
            entries
                .iter()
                .map(|e| matches!(e, MenuEntry::Item(i) if i == MENU_SEPARATOR)),
        )?;
    }
    Ok(())
}

fn validate_windows(windows: &[WindowContribution]) -> Result<(), ManifestError> {
    check_ids(
        "windows",
        windows.iter().map(|w| w.id.as_str()),
        MAX_WINDOWS,
    )?;
    for window in windows {
        let field = format!("the title of window \"{}\"", window.id);
        check_text(&field, &window.title, MAX_NAME_LEN)?;
        check_path(&window.html)?;
        let invalid = |why: String| ManifestError::WindowSizeInvalid {
            window: window.id.clone(),
            why,
        };
        for (key, size) in [("min", window.min), ("default", window.default)] {
            let in_range = |side: &u32| (WINDOW_MIN_SIDE..=WINDOW_MAX_SIDE).contains(side);
            if size.is_some_and(|size| !size.iter().all(in_range)) {
                return Err(invalid(format!(
                    "each side of \"{key}\" must be {WINDOW_MIN_SIDE} to {WINDOW_MAX_SIDE}"
                )));
            }
        }
        if let (Some(min), Some(default)) = (window.min, window.default)
            && (default[0] < min[0] || default[1] < min[1])
        {
            return Err(invalid(
                "\"default\" is smaller than \"min\" on a side".to_string(),
            ));
        }
    }
    Ok(())
}

/// `[a-z0-9]{1,8}`, then not executable.
fn check_extension(point: &str, extension: &str) -> Result<(), ManifestError> {
    let bytes = extension.as_bytes();
    if !(1..=8).contains(&bytes.len())
        || !bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    {
        return Err(ManifestError::InvalidExtension {
            point: point.to_string(),
            why: format!("\"{extension}\" is not 1 to 8 lowercase letters and digits"),
        });
    }
    if EXECUTABLE_EXTENSIONS.contains(&extension) {
        return Err(ManifestError::ExecutableExtension {
            point: point.to_string(),
            extension: extension.to_string(),
        });
    }
    Ok(())
}

fn validate_export_formats(
    formats: &[ExportFormat],
    declared: &Declared<'_>,
) -> Result<(), ManifestError> {
    check_ids(
        "exportFormats",
        formats.iter().map(|f| f.id.as_str()),
        MAX_FORMATS,
    )?;
    for format in formats {
        let point = format!("export format \"{}\"", format.id);
        check_text(
            &format!("the label of {point}"),
            &format.label,
            MAX_NAME_LEN,
        )?;
        check_extension(&point, &format.extension)?;
        if let Some(command) = &format.command {
            declared.command(&point, command)?;
        }
    }
    Ok(())
}

fn validate_import_formats(
    formats: &[ImportFormat],
    declared: &Declared<'_>,
) -> Result<(), ManifestError> {
    check_ids(
        "importFormats",
        formats.iter().map(|f| f.id.as_str()),
        MAX_FORMATS,
    )?;
    for format in formats {
        let point = format!("import format \"{}\"", format.id);
        check_text(
            &format!("the label of {point}"),
            &format.label,
            MAX_NAME_LEN,
        )?;
        let invalid = |why: String| ManifestError::InvalidExtension {
            point: point.clone(),
            why,
        };
        if !(1..=MAX_FORMAT_EXTENSIONS).contains(&format.extensions.len()) {
            return Err(invalid(format!(
                "it must list 1 to {MAX_FORMAT_EXTENSIONS} extensions"
            )));
        }
        let mut seen = BTreeSet::new();
        if let Some(repeat) = format.extensions.iter().find(|e| !seen.insert(e.as_str())) {
            return Err(invalid(format!("\"{repeat}\" is listed more than once")));
        }
        for extension in &format.extensions {
            check_extension(&point, extension)?;
        }
        if let Some(command) = &format.command {
            declared.command(&point, command)?;
        }
    }
    Ok(())
}

fn malformed(why: String) -> ManifestError {
    ManifestError::Json(why)
}

fn validate_print_pages(
    pages: &[PrintPageContribution],
    declared: &Declared<'_>,
) -> Result<(), ManifestError> {
    check_ids(
        "printPages",
        pages.iter().map(|p| p.id.as_str()),
        MAX_PRINT_PAGES,
    )?;
    for page in pages {
        let point = format!("print page \"{}\"", page.id);
        check_text(&format!("the label of {point}"), &page.label, MAX_NAME_LEN)?;
        declared.command(&point, &page.count)?;
        declared.command(&point, &page.page)?;
        if page.orientation.is_some() && page.area != PrintArea::Paper {
            return Err(malformed(format!(
                "{point}: orientation needs \"area\": \"paper\""
            )));
        }
        validate_options(&point, &page.options)?;
        validate_limits(&point, &page.options)?;
    }
    Ok(())
}

fn validate_options(page_point: &str, options: &[OptionField]) -> Result<(), ManifestError> {
    check_ids(
        &format!("the options of {page_point}"),
        options.iter().map(|o| o.id.as_str()),
        MAX_PRINT_OPTIONS,
    )?;
    for option in options {
        let point = format!("option \"{}\" of {page_point}", option.id);
        check_text(
            &format!("the label of {point}"),
            &option.label,
            MAX_NAME_LEN,
        )?;
        validate_option(&point, option)?;
    }
    Ok(())
}

fn validate_option(point: &str, option: &OptionField) -> Result<(), ManifestError> {
    let bad = |why: &str| malformed(format!("{point}: {why}"));
    let ranged = matches!(option.kind, OptionKind::Number | OptionKind::Length);
    if !ranged && (option.min.is_some() || option.max.is_some() || option.step.is_some()) {
        return Err(bad("min, max and step belong to number and length options"));
    }
    if option.step.is_some_and(|s| s <= 0.0) {
        return Err(bad("step must be greater than zero"));
    }
    if let (Some(min), Some(max)) = (option.min, option.max)
        && min > max
    {
        return Err(bad("min is greater than max"));
    }
    let select = option.kind == OptionKind::Select;
    if !select && !option.choices.is_empty() {
        return Err(bad("only a select option has choices"));
    }
    if select {
        if !(1..=MAX_OPTION_CHOICES).contains(&option.choices.len()) {
            return Err(bad(&format!(
                "a select option needs 1 to {MAX_OPTION_CHOICES} choices"
            )));
        }
        let mut seen = BTreeSet::new();
        for choice in &option.choices {
            let n = choice.value.chars().count();
            if !(1..=MAX_CHOICE_VALUE).contains(&n) {
                return Err(ManifestError::TextTooLong {
                    field: format!("a choice value of {point}"),
                    limit: MAX_CHOICE_VALUE,
                });
            }
            if !seen.insert(choice.value.as_str()) {
                return Err(bad(&format!(
                    "the choice value \"{}\" is listed more than once",
                    choice.value
                )));
            }
            check_text(
                &format!("a choice label of {point}"),
                &choice.label,
                MAX_NAME_LEN,
            )?;
        }
    }
    let Some(default) = &option.default else {
        return Ok(());
    };
    let fits = match option.kind {
        OptionKind::Check => default.is_boolean(),
        OptionKind::Text => default
            .as_str()
            .is_some_and(|s| s.chars().count() <= MAX_OPTION_TEXT),
        OptionKind::Number | OptionKind::Length => default.as_f64().is_some_and(|n| {
            n.is_finite() && option.min.is_none_or(|m| n >= m) && option.max.is_none_or(|m| n <= m)
        }),
        OptionKind::Select => default
            .as_str()
            .is_some_and(|s| option.choices.iter().any(|c| c.value == s)),
    };
    if fits {
        Ok(())
    } else {
        Err(bad("the default does not fit the kind of option"))
    }
}

/// The choices' `limits`, once every option of the set has passed
/// [`validate_option`].
fn validate_limits(page_point: &str, options: &[OptionField]) -> Result<(), ManifestError> {
    // Each target, and the select that limits it.
    let mut limited_by = BTreeMap::new();
    for option in options {
        let point = format!("option \"{}\" of {page_point}", option.id);
        let bad = |why: String| malformed(format!("{point}: {why}"));
        for (id, limit) in option.choices.iter().flat_map(|c| &c.limits) {
            let Some(target) = options.iter().find(|o| o.id == *id) else {
                return Err(bad(format!(
                    "limits name \"{id}\", which is not an option of the set"
                )));
            };
            if !matches!(target.kind, OptionKind::Number | OptionKind::Length) {
                return Err(bad(format!(
                    "limits name \"{id}\", which is not a number or length option"
                )));
            }
            let bounds = [limit.min, limit.max];
            if bounds == [None, None] {
                return Err(bad(format!("the limit on \"{id}\" needs min or max")));
            }
            let narrows = |n: f64| {
                n.is_finite()
                    && target.min.is_none_or(|m| n >= m)
                    && target.max.is_none_or(|m| n <= m)
            };
            if !bounds.into_iter().flatten().all(narrows) {
                return Err(bad(format!(
                    "the limit on \"{id}\" is outside the option's min and max"
                )));
            }
            if let (Some(min), Some(max)) = (limit.min.or(target.min), limit.max.or(target.max))
                && min > max
            {
                return Err(bad(format!(
                    "the limit on \"{id}\" leaves min greater than max"
                )));
            }
            if limited_by
                .insert(id, &option.id)
                .is_some_and(|other| other != &option.id)
            {
                return Err(bad(format!(
                    "another select option already limits \"{id}\""
                )));
            }
        }
    }
    Ok(())
}

fn validate_sheets(
    sheets: &[SheetContribution],
    declared: &Declared<'_>,
) -> Result<(), ManifestError> {
    check_ids("sheets", sheets.iter().map(|s| s.id.as_str()), MAX_SHEETS)?;
    for sheet in sheets {
        let point = format!("sheet \"{}\"", sheet.id);
        check_text(&format!("the title of {point}"), &sheet.title, MAX_NAME_LEN)?;
        declared.command(&point, &sheet.rows)?;
        if let Some(on_row) = &sheet.on_row {
            declared.command(&point, on_row)?;
        }
    }
    Ok(())
}
