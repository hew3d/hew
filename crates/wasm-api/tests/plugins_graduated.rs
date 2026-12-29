//! The plugin exports are part of every kernel module (GRADUATION-PLAN D43,
//! D47): naming each one compiles in a production build. The built module's
//! generated types are checked by `scripts/check-production-artifacts.mjs`.

use wasm_api::Scene;

#[test]
fn every_plugin_export_exists_in_this_build() {
    let _ = Scene::note_plugin_state;
    let _ = Scene::note_ui_event;
    let _ = Scene::node_for_public_id;
    let _ = Scene::api_connection_set_grant;
    let _ = Scene::api_connection_begin_read_scope;
    let _ = Scene::api_connection_end_read_scope;
}
