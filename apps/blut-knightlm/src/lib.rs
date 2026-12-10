//! **blut-knightlm**: the KnightLM cookbook for BLUT.
//!
//! One recipe, `knightlm_lora`, takes the audited knightlm-lichess-v2 corpus to
//! a registered, evaluated image-text LoRA adapter. It adds `materialize_corpus`,
//! `evaluate_checkpoint`, the run-state `claim_run` and `register_run`, and a
//! rerunnable `register_corpus` around the standard `register_dataset`; the
//! trainer is the standard `hf_sft_train` (blut-cookbooks, image-text support).
//! The Python payload (`python/knightlm_blut`) holds the corpus conversion and
//! the evaluation wrapper; the prompt itself is always `model.prompt`.

pub mod profile;
pub mod recipes;
pub mod runctx;
pub mod stages;

pub use blut::framework::code_identity::BuildIdentity;
pub use blut::framework::{Cookbook, Registry};

use blut::recipes::recipe::RecipeDef;

pub static KNIGHTLM_RECIPES: &[&RecipeDef] = &[&recipes::knightlm_lora::DEF];

/// The KnightLM cookbook: the recipes plus the stages they wire.
pub struct KnightlmCookbook;

impl Cookbook for KnightlmCookbook {
    fn name(&self) -> &'static str {
        "knightlm"
    }
    fn recipes(&self) -> &'static [&'static RecipeDef] {
        KNIGHTLM_RECIPES
    }
    fn identity(&self) -> Option<BuildIdentity> {
        Some(identity())
    }
}

/// This build of the KnightLM cookbook: the crate's name and version, the last
/// commit that touched its code, and a digest of uncommitted changes to it
/// (`build.rs` says what the scope covers). [`Registry::code_identity`] folds
/// it into every stage cache key, so a `blut-knightlm` built from other code
/// never reuses a cached result. The Python a `train_model` node runs from its
/// `code_dirs` is covered by that node's `code_sha256` instead.
pub fn identity() -> BuildIdentity {
    blut::cookbook_identity!()
}

/// A [`Registry`] containing exactly the KnightLM cookbook.
pub fn registry() -> Registry {
    let mut r = Registry::new();
    r.register(Box::new(KnightlmCookbook));
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookbook_registers_its_recipe() {
        let r = registry();
        assert!(r.find("knightlm_lora").is_some());
        assert_eq!(r.all().count(), 1);
        assert_eq!(KnightlmCookbook.name(), "knightlm");
    }

    /// The registry's code identity carries this build, so no cache key of a
    /// `blut-knightlm` binary is the engine's alone.
    #[test]
    fn the_registry_identity_covers_this_build() {
        let id = identity();
        assert_eq!(id.name, env!("CARGO_PKG_NAME"));
        assert_eq!(id.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(KnightlmCookbook.identity(), Some(id.clone()));
        let code = registry().code_identity();
        assert!(code.cookbooks.contains(&id), "{code}");
        assert!(code.unidentified.is_empty(), "{code}");
    }

    /// Built from this repository's git checkout (every test run here and in
    /// CI), the identity names a commit: a 40-hex object id.
    #[test]
    fn a_git_build_names_its_commit() {
        let commit = identity()
            .commit
            .expect("built inside the KnightLM git checkout");
        assert_eq!(commit.len(), 40, "{commit}");
        assert!(commit.bytes().all(|b| b.is_ascii_hexdigit()), "{commit}");
    }
}
