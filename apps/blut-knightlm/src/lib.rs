//! **blut-knightlm**: the KnightLM cookbook for BLUT.
//!
//! Recipes:
//! - `knightlm_lora`: the audited knightlm-lichess-v2 corpus to a registered,
//!   evaluated image-text LoRA adapter, through the standard `hf_sft_train`;
//! - `knightlm_head`: the human-only move head, trained jointly with an adapter
//!   or alone on the frozen base, through the generic `train_model`;
//! - `knightlm_board`: an image-text LoRA on the corpus's own prompts and loss
//!   spans, through the generic `train_model`;
//! - `knightlm_encoder`: a projector from a frozen, pretrained board encoder,
//!   with an adapter or alone, through the generic `train_model`.
//!
//! Its stages are `materialize_corpus`, `evaluate_checkpoint`, the run-state
//! `claim_run` and `register_run`, and a rerunnable `register_corpus` around
//! the standard `register_dataset`; the trainers are blut-cookbooks'. The
//! Python payload (`python/knightlm_blut`) holds the corpus conversion, the
//! trainer's KnightLM ingredients and the evaluation wrapper; the prompt itself
//! is always `model.prompt`.

pub mod code;
pub mod profile;
pub mod recipes;
pub mod runctx;
pub mod stages;

use std::sync::Arc;

pub use blut::framework::code_identity::BuildIdentity;
pub use blut::framework::{Cookbook, Registry};

use blut::framework::stage::{ErasedStageCtor, Stage, StageDyn};
use blut::recipes::recipe::RecipeDef;

pub static KNIGHTLM_RECIPES: &[&RecipeDef] = &[
    &recipes::knightlm_lora::DEF,
    &recipes::knightlm_head::DEF,
    &recipes::knightlm_board::DEF,
    &recipes::knightlm_encoder::DEF,
];

/// The stages a plan file can name (`blut-knightlm plan check`). The draft
/// board-encoder stages are left out, so that nothing can launch them.
static KNIGHTLM_STAGES: &[(&str, ErasedStageCtor)] = &[
    (<stages::MaterializeCorpus as Stage>::NAME, || {
        Arc::new(stages::MaterializeCorpus) as Arc<dyn StageDyn>
    }),
    (<stages::RegisterCorpus as Stage>::NAME, || {
        Arc::new(stages::RegisterCorpus) as Arc<dyn StageDyn>
    }),
    (<stages::ClaimRun as Stage>::NAME, || {
        Arc::new(stages::ClaimRun) as Arc<dyn StageDyn>
    }),
    (<stages::EvaluateCheckpoint as Stage>::NAME, || {
        Arc::new(stages::EvaluateCheckpoint) as Arc<dyn StageDyn>
    }),
    (<stages::RegisterRun as Stage>::NAME, || {
        Arc::new(stages::RegisterRun) as Arc<dyn StageDyn>
    }),
];

/// The KnightLM cookbook: the recipes plus the stages they wire.
pub struct KnightlmCookbook;

impl Cookbook for KnightlmCookbook {
    fn name(&self) -> &'static str {
        "knightlm"
    }
    fn recipes(&self) -> &'static [&'static RecipeDef] {
        KNIGHTLM_RECIPES
    }
    fn stages_erased(&self) -> &'static [(&'static str, ErasedStageCtor)] {
        KNIGHTLM_STAGES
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

/// The registry of the `blut-knightlm` binary: the KnightLM cookbook, and the
/// core and standard cookbooks whose stages its recipes wire. Each one's build
/// identity is in every stage cache key.
pub fn binary_registry() -> Registry {
    let mut r = registry();
    r.register(Box::new(blut_cookbook_core::CoreCookbook));
    r.register(Box::new(blut_backends::StandardCookbook));
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookbook_registers_its_recipes() {
        let r = registry();
        for name in [
            "knightlm_lora",
            "knightlm_head",
            "knightlm_board",
            "knightlm_encoder",
        ] {
            assert!(r.find(name).is_some(), "{name}");
        }
        assert_eq!(r.all().count(), 4);
        assert_eq!(KnightlmCookbook.name(), "knightlm");
    }

    /// Stage names resolve across the binary's cookbooks by first match, so a
    /// name two of them used would hide one stage.
    #[test]
    fn stage_names_are_unique_in_the_binary() {
        let r = binary_registry();
        for (name, ctor) in KNIGHTLM_STAGES {
            assert_eq!(ctor().name(), *name);
        }
        let mut names: Vec<&str> = [
            KnightlmCookbook.stages_erased(),
            blut_cookbook_core::CoreCookbook.stages_erased(),
            blut_backends::StandardCookbook.stages_erased(),
        ]
        .concat()
        .iter()
        .map(|(name, _)| *name)
        .collect();
        assert!(names.iter().all(|n| r.find_erased_stage(n).is_some()));
        let n = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), n, "{names:?}");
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
