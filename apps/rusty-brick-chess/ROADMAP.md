# RustyBrickChess and KnightLM roadmap

Last reviewed against `main` at the merge of PR #94 (2026-12-05).

## Vision

This repository holds two products that meet at one wire contract.

- **RustyBrickChess (RBC)** is a local, open-source chess workstation that anyone can install:
  play a person on the same device, an engine or an AI model; import and search games; analyse
  with Stockfish; build studies and run tournaments. It reaches models only through an
  OpenAI-compatible API, so it works with no KnightLM present and with any provider.
- **KnightLM** is the research path: a small language model that plays and explains chess from
  the position in front of it. Every claim it makes about the board is checked by the rules
  compiler, and no engine is reachable while it plays; engines serve only as teachers for
  labelled training arms and as post-decision scorers. The open question is how the model should
  see the board: FEN text, graph text, board-native tokens or a board encoder. Each is trained at
  a matched budget and scored on one scorecard against the FEN text control.

The two meet at `/v1/chat/completions` ([the seam](../../docs/model/seam.md)) and share only
`crates/contract`. A new checkpoint reaches the app by a manifest edit, with no app change
([models](../../docs/app/models.md)). The end state: KnightLM becomes the coach and opponent
inside an RBC that people already use for its own sake.

## Where things stand

| Area | State | Where to read |
| --- | --- | --- |
| RBC app | Pre-release `v0.1.0-prealpha.4`: Linux AppImage, deb, rpm; Windows setup.exe, msi. Unsigned; only Linux tried by a person; no macOS build. Stockfish 19 bundled. | [Install](../../docs/app/running.md#install-a-release) |
| RBC interface (`main`) | Home, Play, Train (Puzzles, Openings, Study, Practice), Workbench (Analysis, Database, Engines, Tournaments, Assistant, Compare, Stats) and Settings. Play is one board-first screen with player bars, clocks and a side panel (#94). Not yet in a release. | [Running RBC](../../docs/app/running.md) |
| Playing an AI | Built-in test bot works at once; the KnightLM model is opt-in (**Get the model**, about 1.4 GB). The published adapter plays at about random strength and does not chat. | [Playing an AI](../../docs/app/models.md#playing-an-ai-one-click-opponent) |
| KnightLM serving | `/v1/chat/completions` (play and coach, raw or constrained), `/v1/move`, `/v1/play`, and `knightlm-uci`. | [Seam](../../docs/model/seam.md) |
| KnightLM evaluation | Scorecard with separate axes and no composite score. | [Scorecard](../../docs/model/scorecard.md) |
| KnightLM training | Run 1 short: format learned, random strength, false board claims. S0 rules-QA probes: FEN text and graph text (lite and full) tie at about 44% exact. S1 move-head warm-up: passed its stop rule (top-1 15% against a 3.7% random floor). P0 board-encoder pretrain: pieces and material exact, legal-move set exact only 0.42, so it fails its gate. Every other arm is prepared and waits for the owner's go. No strength claim. | [Training gate](../../docs/model/training-gate.md) |

## RBC: next

| Order | Work | Done when |
| --- | --- | --- |
| 1 | Train and Workbench hubs and their sub-pages in the board-first layout chosen in the prototype. | Each hub opens on one continue item with a board preview; sub-pages lead with the board; layout verified at 900x600, 1280x720 and 1920x1080. |
| 2 | Visual pass: bundled fonts (Bricolage Grotesque, Atkinson Hyperlegible, JetBrains Mono; OFL) and global colour tokens. | One token set drives every page; browser suites pass. |
| 3 | Playtest fixes. | The owner's playtest notes are fixed or answered. |
| 4 | Release 0.2.0: an isolated browser gate against the packaged build ([t-5b6e](../../docs/work/t-5b6e/t-5b6e-qa-engineer-isolate-the-rbc-browser-release-gate.md)), then the tag. | All browser suites pass against the bundle; the owner pushes the tag. |
| later | Windows on a native host ([t-1ce9](../../docs/work/t-1ce9/t-1ce9-release-engineer-qualify-rbc-on-native-windows.md), [t-a226](../../docs/work/t-a226/t-a226-windows-tester-try-the-rbc-source-launcher-on.md)); a macOS build (needs a runner or a Mac); signing if wanted; **Stop** during a provider stall ([t-c168](../../docs/work/t-c168/t-c168-frontend-engineer-make-stop-responsive-during-a.md)); opening-explorer latency (about 1.3 s on a million games). | Each has its own check in the linked ticket. |

## KnightLM: next

Every GPU launch needs the owner's explicit go on a named command. The order and stop rules are
in the [training gate](../../docs/model/training-gate.md).

1. **Board-grounded arms.** T4 and T5 (board encoder, alone and with graph text): does a
   grounded model stop false piece claims? Open choice first: retrain P0 for legal moves, or
   run T4 on it as is.
2. **Grounded reasoning.** Reasoning v2a (short compiler-grounded reasoning) and v2b (quoting
   read-tool results), against Run 1 short.
3. **Board-native tokens.** T1 and T3 on the extended `ctok/1` base.
4. **Move policy.** S1 joint (adapter plus move head), then the 200,000-game pass.
5. **Perceiver.** Image to piece placement, a separate model with its own scorecard.
6. **First real game in RBC** against a served checkpoint
   ([t-8021](../../docs/work/t-8021/t-8021-playtester-try-the-first-knightlm-game-in-rbc.md)),
   published with `scripts/publish_checkpoint.py`.
7. **Scale.** Larger Qwen-class bases (only a 5-step smoke so far), the Burn backend
   ([Track B study](../../docs/model/trackb-smolvlm-study.md)) and more sources
   ([corpus v3](../../docs/model/corpus-v3.md)).

Corpus and evaluation tickets behind these: [t-3458](../../docs/tickets/t-3458.md) (Run 1
corpus, awaiting a signature),
[t-a475](../../docs/work/t-a475/t-a475-data-engineer-inventory-sources-for-run-1.md),
[t-f724](../../docs/work/t-f724/t-f724-data-engineer-build-a-repeatable-chess-etl-loop.md),
[t-5cd8](../../docs/work/t-5cd8/t-5cd8-representation-evaluation-engineer-agree-on-the.md),
[t-ab7d](../../docs/work/t-ab7d/t-ab7d-mlops-cv-engineer-test-the-joined-source-to.md),
[t-c199](../../docs/work/t-c199/t-c199-representation-evaluation-engineer-implement-the.md).

## Owner decisions

- Each training launch, starting with P0 retrain versus T4 first.
- Coach design: strictly engine-free, or allowed to quote engine facts.
- Licences: the Leela network; Lichess studies and broadcasts.
- Sign-offs: SPEC and ADR acceptance, SAS 0.2.1, KLM-WAR-0001, RBCUI-LIB-09, t-3458.
- The RUSTSEC-2026-0459 waiver re-check, due 2026-12-13.
- Release tags.

[`docs/ROADMAP.md`](../../docs/ROADMAP.md) is the generated index of Warrants and tickets; it
lists plans by their recorded status, not by what has shipped.

[Model map](../../docs/model/README.md) · [Training gate](../../docs/model/training-gate.md) ·
[Research plan](../../docs/model/plan.md) · [Architecture spec](../../docs/sas/KnightLM_SAS.md#98-implementation-phases)
