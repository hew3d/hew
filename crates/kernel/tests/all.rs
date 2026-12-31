//! The kernel's integration tests, built as ONE test binary.
//!
//! Each `tests/*.rs` file used to be its own binary: well over a hundred
//! links on every kernel change, and a test run that went through them one
//! at a time. As modules of a single binary they link once and the whole
//! suite runs in parallel across every core.
//!
//! To add a spec file, create `tests/<name>.rs` and declare it below. The
//! test at the bottom fails if a `.rs` file directly in this directory is
//! not declared, so a new spec file cannot sit here unbuilt and unrun. (It
//! does not look inside subdirectories; those are helper modules, reached
//! through the `mod` that owns them.) `crates/kernel/Cargo.toml`
//! turns target auto-discovery off for the same reason.
//!
//! Run one file's tests with its module path as the filter:
//!
//! ```text
//! cargo test -p kernel --test all deform_specs::
//! ```
//!
//! The filter is a substring match, so `document_specs::` also runs
//! `blend_document_specs::`. Add `--exact` with a full test path when only
//! one test is wanted.
//!
//! Shared helpers (`common`, `face_arrangement_support`) are declared once
//! here; a spec file imports them with `use crate::common;`.
//!
//! This file must not be named `main.rs` or `lib.rs`: proptest looks for
//! either next to a source file to decide where failure seeds live, and the
//! `<name>.proptest-regressions` files beside each spec depend on it finding
//! neither.

mod common;
mod face_arrangement_support;
mod lock_oracle;

mod annotation_follow_specs;
mod arc_on_face_specs;
mod asset_lifecycle_specs;
mod attr_specs;
mod blend_carried_law_specs;
mod blend_carry_runout_specs;
mod blend_chamfer_degenerate_specs;
mod blend_corner_angle_open_specs;
mod blend_corner_resolve_specs;
mod blend_corner_specs;
mod blend_document_specs;
mod blend_edit_specs;
mod blend_end_outline_corner_specs;
mod blend_end_outline_pick_specs;
mod blend_ext_specs;
mod blend_facet_push_dependents_specs;
mod blend_feature_specs;
mod blend_features_memo_specs;
mod blend_hair_over_limit_specs;
mod blend_history_intact_specs;
mod blend_history_replay_specs;
mod blend_named_face_specs;
mod blend_nothing_builds_specs;
mod blend_numbering_defect_specs;
mod blend_oversize_numbering_specs;
mod blend_pick_candidate_specs;
mod blend_pick_merge_specs;
mod blend_pick_ride_specs;
mod blend_pick_specs;
mod blend_pick_sweep_specs;
mod blend_picks_file_specs;
mod blend_preview_rounds_specs;
mod blend_props;
mod blend_push_fix_specs;
mod blend_push_flush_step_specs;
mod blend_push_near_specs;
mod blend_record_specs;
mod blend_reload_side_rulings_specs;
mod blend_reload_sides_specs;
mod blend_report_lists_specs;
mod blend_resize_below_neighbor_specs;
mod blend_resize_end_specs;
mod blend_resize_side_specs;
mod blend_restore_cost_specs;
mod blend_rim_specs;
mod blend_round_direction_specs;
mod blend_second_round_specs;
mod blend_sharp_corner_miter_specs;
mod blend_sharp_turn_chain_specs;
mod blend_single_edge_specs;
mod blend_size_equals_neighbor_specs;
mod blend_specs;
mod blend_step_end_round_specs;
mod blend_stop_end_open_specs;
mod blend_stop_older_file_specs;
mod blend_strip_edge_pick_specs;
mod blend_swept_convex_end_specs;
mod blend_swept_edit_specs;
mod blend_swept_limit_specs;
mod blend_swept_named_side_specs;
mod blend_swept_side_specs;
mod blend_swept_symmetry_specs;
mod blend_tangent_convexity_specs;
mod blend_trimmed_face_paint_specs;
mod blend_twin_specs;
mod blend_upright_over_chamfer_specs;
mod blend_vertical_edge_specs;
mod blend_zero_limit_specs;
mod boolean_arrangement_cost_specs;
mod boolean_imported_planarity_specs;
mod boolean_in_component_grouped_specs;
mod boolean_many_specs;
mod boolean_near_coplanar_repro;
mod boolean_sliver_specs;
mod boolean_t_junction_specs;
mod boolean_tidy_specs;
mod canonical_uv_order_spec;
mod carry_touched_specs;
mod cell_solid_specs;
mod changes;
mod circle_on_face_edge_specs;
mod climb_guard_specs;
mod clipboard_audit_specs;
mod clipboard_drawing_specs;
mod component_edit_k1_specs;
mod component_edit_k2_specs;
mod component_session_close_specs;
mod component_session_copy_drawing_specs;
mod compound;
mod compute_specs;
mod curves_identity_specs;
mod deep_tree_ops_specs;
mod def_member_transform_specs;
mod definition_delete_undo_specs;
mod deform_specs;
mod detached_sketch_specs;
mod determinism;
mod doc_fuzz_repro_union_imprint_merge;
mod doc_replay_diverge_repro;
mod doc_save_load_hash_repro;
mod document_fuzz;
mod document_fuzz_repro_boolean_staple;
mod document_id;
mod document_specs;
mod double_membership_specs;
mod draft_specs;
mod drawing_fixture;
mod edge_imprint_and_push_specs;
mod effective_hidden;
mod explode_session_specs;
mod face_arrangement_specs;
mod face_arrangement_stage2_specs;
mod face_arrangement_stage3_specs;
mod face_arrangement_stage4_specs;
mod face_arrangement_stage4b_specs;
mod face_edge_attrs;
mod face_plane_specs;
mod faceted_carrier_booleans;
mod flip_specs;
mod follow_me_corner_snap_specs;
mod follow_me_merge_owner_specs;
mod follow_me_occurrence_specs;
mod follow_me_partial_anchor_specs;
mod follow_me_seam_anchor_specs;
mod follow_me_seam_specs;
mod follow_me_split_specs;
mod follow_me_station_span_specs;
mod follow_me_twist_specs;
mod format_v9_specs;
mod frame_owner_props;
mod future_file_specs;
mod geo_specs;
mod golden_file;
mod group_session_specs;
mod group_sketch_specs;
mod health_specs;
mod hew_file_cost_specs;
mod history_budget_specs;
mod hollow_far_from_origin_specs;
mod import_extra_specs;
mod import_instance_material;
mod import_specs;
mod import_split_budget_specs;
mod import_split_holes_specs;
mod import_split_reuse_specs;
mod import_split_skip_code_specs;
mod import_split_skip_reasons_specs;
mod import_split_specs;
mod import_split_twin_specs;
mod imported_mark_specs;
mod imprint_edit_specs;
mod insert_definition;
mod insert_generated_specs;
mod instance_materials;
mod instance_pose_finite_specs;
mod kb25_specs;
mod library_specs;
mod library_stamp_carry_specs;
mod library_update_newer_chain_specs;
mod library_update_newer_specs;
mod library_update_specs;
mod linked_copies_specs;
mod lock_enforcement_specs;
mod lock_specs;
mod loft_consume_specs;
mod loft_specs;
mod logical_edge_reference_specs;
mod make_solid_faces_specs;
mod make_unique_by_path_specs;
mod mend_specs;
mod micro_tilt_rotated_specs;
mod micro_tilt_seam_specs;
mod mixed_transform_specs;
mod near_coplanar_specs;
mod nested_component_specs;
mod nested_serialize_specs;
mod normalize_overflow_specs;
mod object_measure;
mod occurrences;
mod offset_specs;
mod offset_touch_check_specs;
mod offset_trim_specs;
mod offset_wall_arc_specs;
mod op_fuzz;
mod op_fuzz_repro_guard_regime_undo;
mod op_fuzz_repro_imprint_neighbor_push_undo;
mod op_fuzz_repro_imprint_pushpull_undo;
mod op_fuzz_repro_merge_heal_redo;
mod op_fuzz_repro_nonquad_wall_undo;
mod op_fuzz_repro_pushpull_split_split;
mod op_fuzz_repro_replay_drift;
mod op_fuzz_repro_ring_outruns_boundary;
mod op_fuzz_repro_split_pushpull;
mod op_fuzz_repro_split_pushpull_split;
mod op_fuzz_repro_split_split;
mod op_fuzz_repro_ulp_edge_undo;
mod op_specs;
mod open_hangs_fixture_writer;
mod owned_sketch_specs;
mod parent_cycle_specs;
mod patch_specs;
mod path_array_specs;
mod placement_bound_oracle_specs;
mod placement_drawing_specs;
mod plane_units_scale_specs;
mod project_specs;
mod props;
mod push_pull_fold_guard_specs;
mod push_pull_uneven_instance_specs;
mod push_sliver_specs;
mod push_through_cavity_specs;
mod read_filter_specs;
mod rebase;
mod reflection_specs;
mod region_consume_undo_reversal_property_specs;
mod region_consume_undo_reversal_specs;
mod rejoin_solid_specs;
mod repair_fuzz;
mod repair_specs;
mod rescale_annotation_specs;
mod rescale_scene_specs;
mod rescale_scope_specs;
mod reshape_specs;
mod review_fix_specs;
mod review_survivor_specs;
mod revolve_specs;
mod saved_file_reopens_specs;
mod saved_mark_specs;
mod scan_seam_specs;
mod scenes_specs;
mod serialize_specs;
mod session_boolean_fold_specs;
mod session_draft_scope_specs;
mod session_fuzz;
mod session_redo_specs;
mod shallow_seam_large_face_specs;
mod shallow_seam_specs;
mod shell_specs;
mod sid_specs;
mod sketch_bulk_specs;
mod sketch_corner_specs;
mod sketch_edit_topology_specs;
mod sketch_faceless_specs;
mod sketch_non_finite_specs;
mod sketch_solid_model_specs;
mod sketch_specs;
mod smooth_specs;
mod smoothness_specs;
mod soften_specs;
mod split_face_hole_reassign_repro;
mod split_face_lens_orientation_repro;
mod split_face_notch_chord_repro;
mod split_face_same_edge_repro;
mod station_specs;
mod subdiv_specs;
mod surface_claim_guard;
mod surface_class_specs;
mod surface_ref_specs;
mod tag_import_specs;
mod tag_many_specs;
mod tag_rename_specs;
mod takes_part_specs;
mod tangent_loop_specs;
mod texture_axes_specs;
mod tilted_box_boolean_specs;
mod touching_holes_cause_specs;
mod touching_holes_opposite_pocket_specs;
mod touching_holes_reach_specs;
mod touching_holes_specs;
mod transaction_specs;
mod transform_exact_specs;
mod triangulate_equality_specs;
mod triangulate_props;
mod triangulate_shared_chain_specs;
mod triangulate_shared_edge_specs;
mod triangulate_shared_random_specs;
mod triangulate_touching_hole_specs;
mod undo_attr_restore_specs;
mod unit_key_specs;
mod untangle_rule_specs;
mod untangle_specs;
mod uv_frame_transform_specs;
mod volume_far_from_origin_specs;
mod walk_budget_specs;
mod wire_faces_specs;

/// Every `tests/*.rs` file is declared above. Auto-discovery is off, so a
/// file that is not declared would never be compiled, and its tests would
/// pass by not existing.
#[test]
fn every_spec_file_in_this_directory_is_declared() {
    let declared: std::collections::BTreeSet<&str> = include_str!("all.rs")
        .lines()
        .filter_map(|line| line.strip_prefix("mod ")?.strip_suffix(';'))
        .collect();
    let dir = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    )
    .join("tests");
    let mut undeclared = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "rs") {
            let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
            if name != "all" && !declared.contains(name.as_str()) {
                undeclared.push(name);
            }
        }
    }
    undeclared.sort();
    assert!(
        undeclared.is_empty(),
        "tests/{{{}}}.rs exist but are not declared in tests/all.rs, so they never run",
        undeclared.join(",")
    );
}
