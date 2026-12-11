"""The bodies of KnightLM's training loops as reusable functions, for BLUT's generic trainer to call.

- `common`: what every loop does. The step plan, the optimizer's parameter groups, the per-step scheduler, reading
  micro-batches and accumulation windows off a row stream, and the clipped optimizer step.
- `head`: the move-head (arm S1, dropped 2026-12-10) micro and window steps of `model.policy_head.joint.train_loop`.
- `task`: the micro and window steps of `model.encoder.task.train_loop`, whose text-only form `model.train.masked` runs.
- `lm`: the language-model pieces of the reference trainer `model.train.harness`.

The standalone loops (`joint.train_loop`, `harness.train`) and the plan of `model.train.run` call these functions,
so a recipe that calls them trains the same way. `test_golden` pins what the move-head loop computes, bit for bit.

`common` and `lm` import nothing from outside this package at import time. `head` imports
`model.policy_head.joint`, so `joint.train_loop` imports `head` inside the function. Torch and transformers are
imported where they are used.
"""
