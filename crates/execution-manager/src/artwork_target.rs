//! Conservative generation-invalidated `ArtworkTarget` validator (NQ-02).
//!
//! `VGCoreAuto.tlb` (`23.5`) exposes no `IVGPage.StaticID` property, and CorelDRAW
//! auto-renames default `"Page 1"` / `"Page 2"` labels on `Page.MoveTo(Index)`.
//! Therefore logical page identity uses a backend-minted `page_token` bound to
//! `(session_id, generation, document_key, page_index)` where any page reorder,
//! addition, deletion, or document closure advances `generation` and retires prior
//! handles (`NOT_DISPATCHED`).

use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtworkTargetHandle {
    pub session_id: String,
    pub generation: u64,
    pub document_key: String,
    pub page_token: String,
    pub page_index: u32,
    pub layer_name: String,
    pub is_master_or_special: bool,
}

#[derive(Debug, Clone)]
pub struct PageSnapshot {
    pub page_token: String,
    pub page_index: u32,
    pub normal_layers: BTreeSet<String>,
}

#[derive(Debug, Clone)]
pub struct ArtworkTargetValidator {
    session_id: String,
    generation: u64,
    documents: BTreeMap<String, Vec<PageSnapshot>>,
}

impl ArtworkTargetValidator {
    pub fn new(session_id: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            generation: 1,
            documents: BTreeMap::new(),
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn register_document(&mut self, document_key: &str, pages: Vec<PageSnapshot>) {
        self.generation += 1;
        self.documents.insert(document_key.to_string(), pages);
    }

    pub fn reorder_page(
        &mut self,
        document_key: &str,
        from_index: u32,
        to_index: u32,
    ) -> Result<(), &'static str> {
        let pages = self
            .documents
            .get_mut(document_key)
            .ok_or("Unknown document.")?;
        let pos = pages
            .iter()
            .position(|p| p.page_index == from_index)
            .ok_or("Source page index not found.")?;
        let target_pos = pages
            .iter()
            .position(|p| p.page_index == to_index)
            .ok_or("Target page index not found.")?;
        pages.swap(pos, target_pos);
        for (idx, p) in pages.iter_mut().enumerate() {
            p.page_index = (idx + 1) as u32;
        }
        // Any page reorder advances generation, invalidating prior ordinal/generation handles.
        self.generation += 1;
        Ok(())
    }

    pub fn delete_page(&mut self, document_key: &str, page_index: u32) -> Result<(), &'static str> {
        let pages = self
            .documents
            .get_mut(document_key)
            .ok_or("Unknown document.")?;
        let before = pages.len();
        pages.retain(|p| p.page_index != page_index);
        if pages.len() == before {
            return Err("Page index not found.");
        }
        for (idx, p) in pages.iter_mut().enumerate() {
            p.page_index = (idx + 1) as u32;
        }
        self.generation += 1;
        Ok(())
    }

    pub fn close_document(&mut self, document_key: &str) {
        self.documents.remove(document_key);
        self.generation += 1;
    }

    pub fn validate(&self, handle: &ArtworkTargetHandle) -> Result<(), &'static str> {
        if handle.session_id != self.session_id {
            return Err("Stale session identity (NOT_DISPATCHED).");
        }
        if handle.generation != self.generation {
            return Err("Stale generation (NOT_DISPATCHED).");
        }
        if handle.is_master_or_special {
            return Err("Master or special layers are excluded (NOT_DISPATCHED).");
        }
        let pages = self
            .documents
            .get(&handle.document_key)
            .ok_or("Unknown or closed document (NOT_DISPATCHED).")?;
        let page = pages
            .iter()
            .find(|p| p.page_token == handle.page_token && p.page_index == handle.page_index)
            .ok_or("Stale or deleted page reference (NOT_DISPATCHED).")?;
        if !page.normal_layers.contains(&handle.layer_name) {
            return Err("Layer does not belong to target page (NOT_DISPATCHED).");
        }
        Ok(())
    }
}
