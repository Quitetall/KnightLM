# RustyBrickChess and KnightLM roadmap

Last reviewed against `main` at the merge of PR #191 (2026-12-10).

## Vision

This repository holds two products that meet at one wire contract.

- **RustyBrickChess (RBC)** is a local, open-source chess workstation that anyone can install:
  play a person on the same device, an engine or an AI model; import and search games; analyse
  with Stockfish; build studies and run tournaments. It reaches models only through an
  OpenAI-compatible API, so it works with no KnightLM present and with any provider.
- **KnightLM** is the research path: one plain language model that learns to play chess and to talk
  about it. Engines label its training data, and no engine is reachable while it plays. No chess
  network is connected to it. The rules compiler checks what it claims about a board. The open
  question is whether one small model can do both well. [One model](../../docs/model/one-model.md)
  has the design.

The two meet at `/v1/chat/completions` ([the seam](../../docs/model/seam.md)) and share only
`crates/contract`. A new checkpoint reaches the app by a manifest edit, with no app change
([models](../../docs/app/models.md)). The end state: KnightLM becomes the coach and opponent
inside an RBC that people already use for its own sake.

## Where things stand

| Area | State | Where to read |
| --- | --- | --- |
| RBC app | Pre-release `v0.1.0-prealpha.6`; `prealpha.7` is drafted and waits for the owner to publish it. Linux AppImage, deb, rpm; Windows setup.exe, msi. Unsigned; only Linux tried by a person; no macOS build. Stockfish 19 bundled. | [Install](../../docs/app/running.md#install-a-release) |
| RBC interface (`main`) | UI v2 ("Deep water" look; three more in Settings). Home shows your recent games, puzzles from your mistakes and a study in progress. Play is one board-first screen (#94); finished games go to the Library. Game Review gives accuracy, move labels, an eval graph and key moments; with a model set up you can also ask the coach about a move. Analysis has engine lines that preview on hover and an explorer tab. Puzzles come from your games or Lichess. Openings and Library each have their own board. Study supports per-move comments, marks, saved arrows and guess-the-move. Text mode, the command bar (`/`) and the shortcut sheet (`?`) work from the keyboard. The new look, tabs and command bar are in `prealpha.6`; the rest comes with `prealpha.7`. | [Running RBC](../../docs/app/running.md) |
| Playing an AI | Built-in test bot works at once; the KnightLM model is opt-in (**Get the model**, about 1.4 GB). The published adapter plays at about random strength and does not chat. | [Playing an AI](../../docs/app/models.md#playing-an-ai-one-click-opponent) |
| KnightLM serving | `/v1/chat/completions` (play and coach, raw or constrained), `/v1/move`, `/v1/play`, and `knightlm-uci`. | [Seam](../../docs/model/seam.md) |
| KnightLM evaluation | Scorecard with separate axes and no composite score. | [Scorecard](../../docs/model/scorecard.md) |
| KnightLM training | Nothing has trained under the new design. Before it, Run 1 short learned the format but plays at random strength with false board claims; FEN text and graph text tied at about 44% on rules questions; a separate board encoder failed its gate and was dropped. | [One model](../../docs/model/one-model.md), [past results](../../docs/model/training-gate.md) |

## RBC: next

| Order | Work | Done when |
| --- | --- | --- |
| 1 | Publish `prealpha.7`, the finished UI v2. | The owner publishes the draft. |
| 2 | Playtest UI v2. | The owner's playtest notes are fixed or answered. |
| 3 | Release 0.2.0: an isolated browser gate against the packaged build ([t-5b6e](../../docs/work/t-5b6e/t-5b6e-qa-engineer-isolate-the-rbc-browser-release-gate.md)), then the tag. | All browser suites pass against the bundle; the owner pushes the tag. |
| later | Windows on a native host ([t-1ce9](../../docs/work/t-1ce9/t-1ce9-release-engineer-qualify-rbc-on-native-windows.md), [t-a226](../../docs/work/t-a226/t-a226-windows-tester-try-the-rbc-source-launcher-on.md)); a macOS build (needs a runner or a Mac); signing if wanted; **Stop** during a provider stall ([t-c168](../../docs/work/t-c168/t-c168-frontend-engineer-make-stop-responsive-during-a.md)); opening-explorer latency (about 1.3 s on a million games). | Each has its own check in the linked ticket. |

## KnightLM: next

Every GPU launch needs the owner's explicit go on a named command. [One model](../../docs/model/one-model.md#order-of-work-and-gates)
has the gate each step must pass.

1. **A thin coach, with no training.** The [facts command](../../crates/cli/src/position_facts.rs) is done: who attacks,
   defends and pins what, and what each move of a line does. Next are the writer and a blind test of 50 explanations.
2. **Data.** Lichess's Stockfish-scored positions and puzzles, balanced from opening to endgame.
3. **A trainer and a speed test**, one token per square.
4. **Short runs** of five arms, about an hour each.
5. **One night** on the best one, then games against known opponents.
6. **Talking**, mixed in without losing strength.
7. **A larger base model**, and a first real game in RBC
   ([t-8021](../../docs/work/t-8021/t-8021-playtester-try-the-first-knightlm-game-in-rbc.md)).

## Owner decisions

- Each training launch.
- The engine rule in SPEC, the SAS and the Warrants: [proposed wording](../../docs/model/one-model.md#the-engine-rule-wording-waiting-for-the-owner).
- Licences: whether share-alike text (Wikipedia, Wikibooks) may be trained on; the Leela network, for scoring; Lichess
  studies and broadcasts.
- Whether to close the Run 1 tickets the new design replaced: t-a475, t-f724, t-5cd8, t-ab7d, t-c199.
- Sign-offs: SPEC and ADR acceptance, SAS 0.2.1, KLM-WAR-0001, RBCUI-LIB-09, t-3458.
- Release tags.

[`docs/ROADMAP.md`](../../docs/ROADMAP.md) is the generated index of Warrants and tickets; it
lists plans by their recorded status, not by what has shipped.

[Model map](../../docs/model/README.md) · [Training gate](../../docs/model/training-gate.md) ·
[Research plan](../../docs/model/plan.md) · [Architecture spec](../../docs/sas/KnightLM_SAS.md#98-implementation-phases)
