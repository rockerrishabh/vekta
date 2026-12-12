//! S17 preview hardening acceptance tests.
//!
//! Rejection logic is tested at the core boundary
//! (`vekta_core::ops::validate_preview_commands` / `check_preview_json_len`)
//! because constructing `JsValue` errors panics on non-wasm32 hosts;
//! the WASM entry points are tested on their Ok paths only.

use vekta_core::ops::{
    MAX_PREVIEW_COMMANDS, MAX_PREVIEW_COMMANDS_JSON_BYTES, check_preview_json_len,
    validate_preview_commands,
};
use vekta_core::{Document, EditorCommand, NodeId, RgbaColor, Transaction, TransactionId};
use vekta_wasm::VektaWasmEngine;

fn engine_with_rect() -> (VektaWasmEngine, NodeId, NodeId, Document) {
    let mut engine = VektaWasmEngine::new();
    engine.resize(800.0, 600.0, 1.0).unwrap();
    let view: serde_json::Value = serde_json::from_str(&engine.view_state_json().unwrap()).unwrap();
    let page_id: NodeId = serde_json::from_value(view["active_page_id"].clone()).unwrap();
    let rect_id = NodeId::new();
    let mut tx = Transaction::new(
        0,
        "setup",
        vec![EditorCommand::CreateRectangle {
            id: rect_id,
            page_id,
            name: None,
            x: 10.0,
            y: 10.0,
            width: 100.0,
            height: 80.0,
            fill: RgbaColor::WHITE,
        }],
    );
    tx.transaction_id = TransactionId::new();
    engine
        .apply_transaction_json(&serde_json::to_string(&tx).unwrap())
        .unwrap();
    let doc: Document = serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    (engine, page_id, rect_id, doc)
}

#[test]
fn preview_byte_and_count_caps_reject_oversized_inputs() {
    // Byte cap (pre-parse admission).
    assert!(check_preview_json_len(1024).is_ok());
    assert!(check_preview_json_len(MAX_PREVIEW_COMMANDS_JSON_BYTES).is_ok());
    let err = check_preview_json_len(MAX_PREVIEW_COMMANDS_JSON_BYTES + 1).unwrap_err();
    assert!(
        err.to_string().contains("exceeds the maximum size"),
        "got {err}"
    );

    // The reproduced 200k-command payload exceeds the byte cap outright.
    let (_engine, _page, rect_id, doc) = engine_with_rect();
    let commands: Vec<EditorCommand> = (0..200_000)
        .map(|_| EditorCommand::SetFill {
            node_ids: vec![rect_id],
            fill: RgbaColor::BLACK,
        })
        .collect();
    let json = serde_json::to_string(&commands).unwrap();
    assert!(json.len() > MAX_PREVIEW_COMMANDS_JSON_BYTES);
    assert!(check_preview_json_len(json.len()).is_err());

    // Count cap (post-parse admission).
    let too_many: Vec<EditorCommand> = (0..MAX_PREVIEW_COMMANDS + 1)
        .map(|_| EditorCommand::SetFill {
            node_ids: vec![rect_id],
            fill: RgbaColor::BLACK,
        })
        .collect();
    let err = validate_preview_commands(&doc, &too_many).unwrap_err();
    assert!(
        err.to_string().contains("exceeds the maximum of 256"),
        "got {err}"
    );
}

#[test]
fn structural_and_mutation_commands_rejected_from_preview() {
    let (_engine, page_id, rect_id, doc) = engine_with_rect();
    let rejected: Vec<EditorCommand> = vec![
        EditorCommand::CreatePage {
            id: NodeId::new(),
            name: Some("nope".to_string()),
            width: 100.0,
            height: 100.0,
            background: RgbaColor::WHITE,
            surface: vekta_core::PageSurface::LegacyBounded,
        },
        EditorCommand::CreateRectangle {
            id: NodeId::new(),
            page_id,
            name: None,
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            fill: RgbaColor::BLACK,
        },
        EditorCommand::DeleteNodes {
            node_ids: vec![rect_id],
        },
        EditorCommand::ReparentNodes {
            node_ids: vec![rect_id],
            new_parent_id: page_id,
            index: None,
        },
        EditorCommand::InsertSubtree {
            parent_id: page_id,
            index: None,
            root_id: rect_id,
            nodes: vec![],
        },
    ];
    for cmd in rejected {
        let err = validate_preview_commands(&doc, std::slice::from_ref(&cmd)).unwrap_err();
        assert!(
            err.to_string().contains("not allowed"),
            "expected allowlist rejection, got {err}"
        );
    }
}

#[test]
fn preview_unknown_target_and_invalid_geometry_rejected() {
    let (_engine, page_id, rect_id, doc) = engine_with_rect();

    let unknown = [EditorCommand::SetFill {
        node_ids: vec![NodeId::new()],
        fill: RgbaColor::BLACK,
    }];
    assert!(validate_preview_commands(&doc, &unknown).is_err());

    let huge = [EditorCommand::SetNodeTransform {
        node_id: rect_id,
        x: 2.0e15,
        y: 0.0,
        width: 10.0,
        height: 10.0,
        rotation_deg: 0.0,
    }];
    let err = validate_preview_commands(&doc, &huge).unwrap_err();
    assert!(err.to_string().contains("magnitude"), "got {err}");

    let tiny = [EditorCommand::SetNodeTransform {
        node_id: rect_id,
        x: 0.0,
        y: 0.0,
        width: 0.5,
        height: 10.0,
        rotation_deg: 0.0,
    }];
    let err = validate_preview_commands(&doc, &tiny).unwrap_err();
    assert!(err.to_string().contains("minimum size"), "got {err}");

    let bad_page = [EditorCommand::ResizePage {
        page_id,
        width: -5.0,
        height: 10.0,
    }];
    assert!(validate_preview_commands(&doc, &bad_page).is_err());

    // Valid allowlisted commands pass.
    let ok = [
        EditorCommand::SetFill {
            node_ids: vec![rect_id],
            fill: RgbaColor::BLACK,
        },
        EditorCommand::SetNodeTransform {
            node_id: rect_id,
            x: 20.0,
            y: 20.0,
            width: 50.0,
            height: 50.0,
            rotation_deg: 15.0,
        },
    ];
    validate_preview_commands(&doc, &ok).unwrap();
}

#[test]
fn valid_preview_is_transient_and_selection_change_resolves_it() {
    let (mut engine, _page, rect_id, _doc) = engine_with_rect();
    // Hold selection constant across comparisons so only the preview
    // fill (not the selection overlay) varies between renders.
    engine.select_node(Some(rect_id.to_string())).unwrap();
    let baseline = engine.render_cpu_rgba_snapshot();
    let revision_before: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();

    let commands = vec![EditorCommand::SetFill {
        node_ids: vec![rect_id],
        fill: RgbaColor::BLACK,
    }];
    let applied = engine
        .preview_inspector_commands_json(&serde_json::to_string(&commands).unwrap())
        .unwrap();
    assert!(applied);
    let previewed = engine.render_cpu_rgba_snapshot();
    assert_ne!(previewed, baseline, "fill preview must change rendering");

    let revision_after: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    assert_eq!(revision_after.revision, revision_before.revision);
    assert_eq!(revision_after.nodes, revision_before.nodes);

    // Selection change resolves the pending preview as exactly one
    // commit (alpha.7 flicker fix): the frame after selection equals
    // the previewed frame, never the stale baseline.
    engine.select_node(Some(rect_id.to_string())).unwrap();
    assert_eq!(
        engine.render_cpu_rgba_snapshot(),
        previewed,
        "selection must resolve the preview, not discard it"
    );
    let after_resolve: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    assert_eq!(after_resolve.revision, revision_before.revision + 1);
    assert!(
        !engine.clear_inspector_preview().unwrap(),
        "preview already resolved by selection"
    );

    // Explicit clear still cancels a fresh preview without committing:
    // rendering returns to the (now black) committed baseline.
    let white = vec![EditorCommand::SetFill {
        node_ids: vec![rect_id],
        fill: RgbaColor::WHITE,
    }];
    engine
        .preview_inspector_commands_json(&serde_json::to_string(&white).unwrap())
        .unwrap();
    assert_ne!(engine.render_cpu_rgba_snapshot(), previewed);
    engine.clear_inspector_preview().unwrap();
    assert_eq!(engine.render_cpu_rgba_snapshot(), previewed);
    let after_clear: Document =
        serde_json::from_str(&engine.export_document_json().unwrap()).unwrap();
    assert_eq!(after_clear.revision, revision_before.revision + 1);
}

#[test]
fn transform_preview_path_still_works() {
    let (mut engine, _page, rect_id, _doc) = engine_with_rect();
    let baseline = engine.render_cpu_rgba_snapshot();
    let applied = engine
        .preview_inspector_transform(&rect_id.to_string(), Some(50.0), None, None, None, None)
        .unwrap();
    assert!(applied);
    assert_ne!(engine.render_cpu_rgba_snapshot(), baseline);
    engine.clear_inspector_preview().unwrap();
    assert_eq!(engine.render_cpu_rgba_snapshot(), baseline);
}
