//! `blut-knightlm`: the KnightLM build of BLUT. Hands the KnightLM, core and
//! standard cookbooks (`binary_registry`) to the BLUT CLI.

fn main() -> anyhow::Result<()> {
    // Before the runtime starts any thread (it sets environment variables).
    blut_cookbook_knightlm::runctx::ensure_trainer_env();
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(blut::cli::run(blut_cookbook_knightlm::binary_registry()))
}
