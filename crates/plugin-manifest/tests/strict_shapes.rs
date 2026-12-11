//! Defects of shape that a looser reader would let through: a window side
//! too large for the number type is still a bad size, and a key written
//! twice in an `icon` or `menus` object is refused, not silently halved.

use plugin_manifest::parse;

fn manifest(contributes: &str) -> String {
    format!(
        r#"{{"manifest":1,"api":1,"id":"com.example.strict","name":"Strict","version":"1.0.0","main":"main.js",
           "contributes":{{"commands":[{{"id":"go","class":"read_only","summary":"Goes."}}],{contributes}}}}}"#
    )
}

fn refusal(contributes: &str) -> &'static str {
    match parse(&manifest(contributes)) {
        Ok(_) => "accepted",
        Err(e) => e.name(),
    }
}

#[test]
fn a_window_side_too_large_for_the_number_type_is_a_bad_size() {
    for key in ["min", "default"] {
        for side in ["4097", "4294967295", "4294967296", "18446744073709551615"] {
            let windows = format!(
                r#""windows":[{{"id":"main","title":"Main","html":"ui.html","{key}":[{side},300]}}]"#
            );
            assert_eq!(refusal(&windows), "window_size_invalid", "{key} {side}");
        }
        // What is not a size at all is a malformed manifest, as before.
        for side in ["-1", "300.5", "\"300\""] {
            let windows = format!(
                r#""windows":[{{"id":"main","title":"Main","html":"ui.html","{key}":[{side},300]}}]"#
            );
            assert_eq!(refusal(&windows), "manifest_malformed", "{key} {side}");
        }
    }
}

#[test]
fn a_key_written_twice_in_an_icon_or_menu_object_is_refused() {
    let action = |icon: &str| {
        format!(r#""actions":[{{"id":"go","label":"Go","command":"go","icon":{icon}}}]"#)
    };
    let menus = |menus: &str| {
        format!(r#""actions":[{{"id":"go","label":"Go","command":"go"}}],"menus":{menus}"#)
    };
    // Each is accepted when its key is written once.
    for ok in [
        action(r#"{"light":"a.svg","dark":"b.svg"}"#),
        menus(r#"{"edit":["go"],"view":["go"]}"#),
        menus(r#"{"edit":[{"submenu":{"en":"More","ja":"x"},"items":["go"]}]}"#),
    ] {
        assert_eq!(refusal(&ok), "accepted", "{ok}");
    }
    for twice in [
        action(r#"{"light":"a.svg","light":"c.svg","dark":"b.svg"}"#),
        action(r#"{"light":"a.svg","dark":"b.svg","dark":"c.svg"}"#),
        menus(r#"{"edit":["go"],"edit":[]}"#),
        menus(r#"{"edit":[{"submenu":"A","submenu":"B","items":["go"]}]}"#),
        menus(r#"{"edit":[{"submenu":"A","items":["go"],"items":["go"]}]}"#),
        menus(r#"{"edit":[{"submenu":{"en":"A","en":"B"},"items":["go"]}]}"#),
    ] {
        assert_eq!(refusal(&twice), "manifest_malformed", "{twice}");
    }
}

#[test]
fn print_page_orientation_and_choice_limits_are_read_strictly() {
    let page = |orientation: &str, limits: &str| {
        format!(
            r#""printPages":[{{"id":"labels","label":"Labels","count":"go","page":"go","area":"paper",
               "orientation":{orientation},"options":[
               {{"id":"sheet","kind":"select","label":"Sheet","choices":[{{"value":"a","label":"A","limits":{limits}}}]}},
               {{"id":"start","kind":"number","label":"Start"}}]}}]"#
        )
    };
    let ok = page(r#""portrait""#, r#"{"start":{"min":1,"max":8}}"#);
    assert_eq!(refusal(&ok), "accepted", "{ok}");

    for orientation in [r#""Portrait""#, r#""auto""#, r#"["portrait"]"#, "1"] {
        let text = page(orientation, "{}");
        assert_eq!(refusal(&text), "manifest_malformed", "{text}");
    }
    for limits in [
        "[]",
        r#"{"start":[]}"#,
        r#"{"start":[1,8]}"#,
        r#"{"start":8}"#,
        r#"{"start":{"max":"8"}}"#,
        r#"{"start":{"max":8},"start":{"max":8}}"#,
        r#"{"start":{"max":8,"max":8}}"#,
        r#"{"start":{"min":1,"min":1}}"#,
    ] {
        let text = page(r#""portrait""#, limits);
        assert_eq!(refusal(&text), "manifest_malformed", "{text}");
    }
}
