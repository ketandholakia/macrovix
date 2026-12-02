use macrovix_execution_manager::artwork_target::{
    ArtworkTargetHandle, ArtworkTargetValidator, PageSnapshot,
};
use std::collections::BTreeSet;

#[test]
fn artwork_target_validator_enforces_ownership_reorder_delete_and_closure_invalidation() {
    let mut validator = ArtworkTargetValidator::new("sess_nq02");
    validator.register_document(
        "doc_scratch_1",
        vec![
            PageSnapshot {
                page_token: "pt_alpha".into(),
                page_index: 1,
                normal_layers: BTreeSet::from(["Layer 1".to_string()]),
            },
            PageSnapshot {
                page_token: "pt_beta".into(),
                page_index: 2,
                normal_layers: BTreeSet::from(["Layer 2".to_string()]),
            },
        ],
    );
    let gen_initial = validator.generation();

    let valid_p1 = ArtworkTargetHandle {
        session_id: "sess_nq02".into(),
        generation: gen_initial,
        document_key: "doc_scratch_1".into(),
        page_token: "pt_alpha".into(),
        page_index: 1,
        layer_name: "Layer 1".into(),
        is_master_or_special: false,
    };
    assert!(validator.validate(&valid_p1).is_ok());

    // Master-layer exclusion
    let mut master = valid_p1.clone();
    master.is_master_or_special = true;
    assert!(validator.validate(&master).is_err());

    // Cross-page layer rejection
    let mut cross_page = valid_p1.clone();
    cross_page.layer_name = "Layer 2".into();
    assert!(validator.validate(&cross_page).is_err());

    // Cross-document rejection
    let mut cross_doc = valid_p1.clone();
    cross_doc.document_key = "doc_other".into();
    assert!(validator.validate(&cross_doc).is_err());

    // Stale session & generation rejection
    let mut stale_sess = valid_p1.clone();
    stale_sess.session_id = "sess_old".into();
    assert!(validator.validate(&stale_sess).is_err());

    let mut stale_gen = valid_p1.clone();
    stale_gen.generation = gen_initial - 1;
    assert!(validator.validate(&stale_gen).is_err());

    // Reorder invalidates prior ordinal/generation handle; rebound handle succeeds
    validator.reorder_page("doc_scratch_1", 2, 1).unwrap();
    assert!(validator.validate(&valid_p1).is_err());

    let rebound_alpha = ArtworkTargetHandle {
        session_id: "sess_nq02".into(),
        generation: validator.generation(),
        document_key: "doc_scratch_1".into(),
        page_token: "pt_alpha".into(),
        page_index: 2,
        layer_name: "Layer 1".into(),
        is_master_or_special: false,
    };
    assert!(validator.validate(&rebound_alpha).is_ok());

    // Delete Page 2 invalidates alpha handle
    validator.delete_page("doc_scratch_1", 2).unwrap();
    assert!(validator.validate(&rebound_alpha).is_err());

    // Document closure invalidates remaining page handle
    let beta_before_close = ArtworkTargetHandle {
        session_id: "sess_nq02".into(),
        generation: validator.generation(),
        document_key: "doc_scratch_1".into(),
        page_token: "pt_beta".into(),
        page_index: 1,
        layer_name: "Layer 2".into(),
        is_master_or_special: false,
    };
    assert!(validator.validate(&beta_before_close).is_ok());
    validator.close_document("doc_scratch_1");
    assert!(validator.validate(&beta_before_close).is_err());
}
