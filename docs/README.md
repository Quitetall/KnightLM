# Documentation

RustyBrickChess (RBC) is the open-source chess workstation. KnightLM is one
small language model that learns to play chess and to talk about it. They meet at [the seam](model/seam.md).

| I want to… | Start here |
| --- | --- |
| Install RBC or open the app | [Running RBC](app/running.md) |
| Contribute: set up, pick a path, find work, open a pull request | [CONTRIBUTING](../CONTRIBUTING.md) |
| See what comes next | [App and model roadmap](../apps/rusty-brick-chess/ROADMAP.md) |
| Understand KnightLM and where it is going | [One model](model/one-model.md), then the [glossary](model/training-glossary.md) |
| Add a training experiment | [Add an experiment](../CONTRIBUTING.md#add-an-experiment), [arms](../arms/README.md) |
| Find a model package or command | [Model map and reading order](model/README.md) |
| Evaluate or serve a checkpoint | [scorecard](model/scorecard.md), [serving](model/serving.md) |
| See what trained before, and what it cost | [training gate](model/training-gate.md) |

## App reference

- [RBC developer reference](../apps/rusty-brick-chess/README.md) covers the API and desktop shell.
- [MCP](app/mcp.md) covers external tools and approvals. [Security](app/security.md) covers the trust boundaries.
- [Database migrations](app/migrations.md) covers schema upgrades and session recovery.

## Release and research evidence

- [Releasing](app/releasing.md) describes how a desktop pre-release is cut.
- [1.0 release notes](releases/release-notes-1.0.md) describe the feature set. The [release candidate](releases/release-candidate.md) records the checks for a specific build.
- [Benchmarks](releases/benchmarks.md) record measured performance and test conditions.
- [Burn and SmolVLM study](model/trackb-smolvlm-study.md) tracks backend parity. [Scaffold verification](model/history/verification.md) records the original fixture checks.

## OpenWarrant records

You can ignore these folders unless you work on a ticket or a signed decision. [`ROADMAP.md`](ROADMAP.md) in this folder is
their generated index, not the project roadmap.

| Path | Contents |
| --- | --- |
| `work/` and `tickets/` | Tickets and Orders, open and done, with their journals (`work/<id>/`; a few Orders sit in `tickets/`) |
| `warrants/` | Directory Warrants, deliverable digests, journals, and evidence |
| `sas/` and `adr/` | Architecture revisions and decision records |
| `authority/` and `gates/` | Authority records and registered checks |
| `generated/` and nested `generated/` directories | Views rebuilt with `war admin compile` |

`openwarrant.toml` also reserves `docs/roadmap/` and `docs/receipts/` for
OpenWarrant. The published app and model roadmap is linked above. See the
[signing guide](contributors/signing.md) for human sign-off on governed work.

Use this index to route readers to the source document. Contributor instructions live in one
place, [CONTRIBUTING](../CONTRIBUTING.md); the Orders themselves stay in `work/` and `tickets/` so
OpenWarrant can find them.
