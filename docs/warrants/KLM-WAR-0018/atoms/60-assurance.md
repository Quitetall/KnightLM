---
schema: oh.war/atom/v1
warrant_uuid: 01a1a566-a5f2-71d6-86c5-3e26a98aadef
role: assurance
jurisdiction: authored
order: 60
classification: internal
---

# Assurance



## Gate Adequacy

Required at `basic`. **Adversarial question:** how could this look done and not be?
Each obligation pairs a positive claim with a refusal: a stale revision, a locked board, a
missing hash, an unapproved write, or a dropped required section. The package test in
`openwarrant/packages.json` is the executable gate; the obligation text is the contract.

## Obligations

### OBL-001: a study is authored entirely through the tools, and a published one refuses edits

- **scope:** the eight study tools against a real repository: create, add a
  chapter, add a board to it, reorder, write notes, publish. No claim about the
  editor's layout or about MCP transport, which have their own checks.
- **evidence:** `a_study_is_authored_end_to_end_over_the_tools` and
  `publishing_a_study_closes_it_to_further_writes` in
  `crates/ai/tests/study_tools.rs`; the second asserts every write is refused with
  `conflict` and a summary that offers a copy.
- **gate:** gate://software.repo.war-check@1.0.0

### OBL-002: every tool the registry advertises is implemented

- **scope:** tools with the `SessionWrite` effect in the built-in registry.
- **evidence:** `every_advertised_tool_is_answered`
  (`crates/ai/tests/study_tools.rs`) calls each one and fails if the host answers
  "no tool called" — a tool a client can see and cannot call is worse than an absent
  one. `every_registered_tool_is_answered_and_one_without_a_source_is_not_offered`
  (`apps/rusty-brick-chess/src/ai_host.rs`) does the same on the host the app runs.
- **gate:** gate://software.repo.war-check@1.0.0

### OBL-003: a published version is frozen, and a branch records its lineage

- **scope:** `publish_study` and `branch_study_from_version` on a study with one
  chapter. Not a claim about concurrent publishing, which the version counter
  refuses rather than serialises.
- **evidence:** `publishing_freezes_the_content_it_published` and
  `a_branch_records_where_it_came_from` in
  `crates/rbc-db/tests/study_versions.rs`: a later chapter does not change the
  frozen bundle, and the branch carries `branched_from {study_id, version}`.
- **gate:** gate://software.repo.war-check@1.0.0

### OBL-004: a manual lock refuses writes without publishing

- **scope:** studies locked through `lock_study`. Boards have their own
  mutability and are not covered here.
- **evidence:** `a_lock_refuses_writes_without_publishing_anything`
  (`crates/rbc-db/tests/study_versions.rs`) and
  `a_locked_study_refuses_a_tool_write` (`crates/ai/tests/study_tools.rs`).
- **gate:** gate://software.repo.war-check@1.0.0

### OBL-005: a bundle round-trips, and unknown fields survive it

- **scope:** `rbc-study/1` documents written by this build, and documents
  carrying fields this build does not know.
- **evidence:** `export_then_parse_then_write_is_lossless_for_what_we_know` and
  `a_field_from_a_newer_build_survives_a_round_trip`
  (`crates/ai/tests/study_bundle.rs`).
- **gate:** gate://software.repo.war-check@1.0.0

### OBL-006: progress is per user and never touches the document

- **scope:** `set_study_progress` and `study_progress` against one study.
- **evidence:** `progress_changes_nothing_about_the_study_or_its_versions` and
  `progress_is_per_user_and_does_not_leak_between_them`
  (`crates/rbc-db/tests/study_progress.rs`).
- **gate:** gate://software.repo.war-check@1.0.0

### OBL-007: the editor does what a person sees it do

- **scope:** the Study tab in a browser: chapters, boards, notes, publish, progress.
- **evidence:** `cdp_study.js` prints `AI_STUDY_PASS` for create, two chapters,
  duplicate, reorder, board strip with primary marking, markdown preview with a
  heading, two items and a bold span, tags, a ticked chapter at 1/3, publish, and
  edits disabled afterwards.
- **gate:** gate://software.repo.war-check@1.0.0

## Residual Risk

### State at the end of the build-out (2026-11-04)

Seven obligations are declared above and every one cites a test that exists and
passes; `war evidence record` mints a receipt for the cited gate. Resolution is
still unreachable by an agent, for three reasons recorded here so the next person
does not rediscover them:

1. **No deliverable is declared.** `war admin deliver KLM-WAR-0018` refuses with
   `deliver.none-declared`: a `deliverables.toml` must name what was delivered
   before delivery can be recorded against it. None of the 21 Warrants has one.
2. **Obligations have no dispositions.** A disposition comes from an independent
   verifier (`war evidence verify --response`), not from the performer, so it
   cannot be written from the same context that did the work.
3. **The gate is corpus-wide.** `software.repo.war-check@1.0.0` runs `war check`
   over every Warrant; it fails while 21 of them are unpublished drafts, and it
   reports the project directory is not a git repository, so identity cannot be
   compared. The receipt in `gate-runs/` therefore says `fail` — honestly, and
   about the corpus rather than about the studies work.

What is left for a person is a signature AND, before it, those three structural
steps. Saying "only a signature remains" would be wrong.


See `90-risks.md` in the planning bundle. Residual risk is accepted by the program owner
until the release gate records otherwise.
